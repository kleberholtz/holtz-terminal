use std::collections::BTreeSet;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use sha2::{Digest, Sha256};

use crate::config::{Profile, ProfileKind};

const MAX_KEY_FILE: u64 = 64 * 1024;
const OPENSSH_MAGIC: &[u8] = b"openssh-key-v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyType {
    Ed25519,
    Rsa4096,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshKey {
    pub name: String,
    pub kind: String,
    pub comment: String,
    pub fingerprint: String,
    pub encrypted: Option<bool>,
    private: Option<PathBuf>,
    public: Option<PathBuf>,
    algorithm: String,
    blob: Vec<u8>,
}

struct PrivateInfo {
    encrypted: bool,
    blob: Option<Vec<u8>>,
}

pub fn default_dir() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join("holtz-terminal-sem-chaves");
    }
    dirs::home_dir().unwrap_or_default().join(".ssh")
}

pub fn list(dir: &Path) -> Vec<SshKey> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let names: BTreeSet<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .map(|n| n.strip_suffix(".pub").map(String::from).unwrap_or(n))
        .collect();
    names.into_iter().filter_map(|name| load(dir, name)).collect()
}

fn load(dir: &Path, name: String) -> Option<SshKey> {
    let private_path = dir.join(&name);
    let public_path = dir.join(format!("{name}.pub"));
    let private = read_small(&private_path).and_then(|text| parse_private(&text));
    let public = read_small(&public_path).and_then(|text| parse_public(&text));
    if private.is_none() && public.is_none() {
        return None;
    }
    let has_public = public.is_some();
    let (algorithm, blob, comment) = public
        .or_else(|| {
            let blob = private.as_ref()?.blob.clone()?;
            Some((blob_algorithm(&blob)?, blob, String::new()))
        })
        .unwrap_or_default();
    if algorithm.contains("-cert-") {
        return None;
    }
    Some(SshKey {
        kind: describe(&algorithm, &blob),
        fingerprint: if blob.is_empty() {
            String::new()
        } else {
            format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(&blob)))
        },
        encrypted: private.as_ref().map(|p| p.encrypted),
        private: private.is_some().then_some(private_path),
        public: has_public.then_some(public_path),
        name,
        comment,
        algorithm,
        blob,
    })
}

fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_KEY_FILE {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(MAX_KEY_FILE).read_to_string(&mut text).ok()?;
    Some(text)
}

fn parse_public(text: &str) -> Option<(String, Vec<u8>, String)> {
    let line = text.lines().find(|l| !l.trim().is_empty())?.trim();
    let mut parts = line.splitn(3, char::is_whitespace);
    let algorithm = parts.next()?.to_string();
    let blob = STANDARD.decode(parts.next()?).ok()?;
    if blob_algorithm(&blob)? != algorithm {
        return None;
    }
    Some((algorithm, blob, parts.next().unwrap_or("").trim().to_string()))
}

fn parse_private(text: &str) -> Option<PrivateInfo> {
    let text = text.trim_start();
    let first = text.lines().next()?.trim();
    if !first.starts_with("-----BEGIN ") || !first.ends_with("PRIVATE KEY-----") {
        return None;
    }
    if first != "-----BEGIN OPENSSH PRIVATE KEY-----" {
        return Some(PrivateInfo { encrypted: text.contains("ENCRYPTED"), blob: None });
    }
    let body: String = text.lines().skip(1).take_while(|l| !l.starts_with("-----")).map(str::trim).collect();
    let data = STANDARD.decode(body).ok()?;
    let mut rest = data.strip_prefix(OPENSSH_MAGIC)?;
    let cipher = read_string(&mut rest)?;
    read_string(&mut rest)?;
    read_string(&mut rest)?;
    read_u32(&mut rest)?;
    let blob = read_string(&mut rest)?.to_vec();
    Some(PrivateInfo { encrypted: cipher != b"none", blob: Some(blob) })
}

fn read_u32(data: &mut &[u8]) -> Option<u32> {
    let (head, tail) = data.split_first_chunk::<4>()?;
    *data = tail;
    Some(u32::from_be_bytes(*head))
}

fn read_string<'a>(data: &mut &'a [u8]) -> Option<&'a [u8]> {
    let len = read_u32(data)? as usize;
    let (head, tail) = data.split_at_checked(len)?;
    *data = tail;
    Some(head)
}

fn blob_algorithm(mut blob: &[u8]) -> Option<String> {
    let name = std::str::from_utf8(read_string(&mut blob)?).ok()?;
    let valid = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "-@.".contains(c));
    valid.then(|| name.to_string())
}

fn rsa_bits(mut blob: &[u8]) -> Option<usize> {
    read_string(&mut blob)?;
    read_string(&mut blob)?;
    let modulus = read_string(&mut blob)?;
    let first = modulus.iter().position(|b| *b != 0)?;
    Some((modulus.len() - first) * 8 - modulus[first].leading_zeros() as usize)
}

fn describe(algorithm: &str, blob: &[u8]) -> String {
    let base = match algorithm {
        "" => "Desconhecido".into(),
        "ssh-rsa" => rsa_bits(blob).map_or("RSA".into(), |bits| format!("RSA {bits}")),
        "ssh-dss" => "DSA".into(),
        a if a.contains("ed25519") => "Ed25519".into(),
        a if a.contains("nistp") => {
            let bits: String = a.split("nistp").nth(1).unwrap_or("").chars().take_while(char::is_ascii_digit).collect();
            format!("ECDSA {bits}")
        }
        a => a.to_string(),
    };
    if algorithm.starts_with("sk-") { format!("{base} (chave física)") } else { base }
}

impl SshKey {
    pub fn has_private(&self) -> bool {
        self.private.is_some()
    }

    pub fn identity(&self) -> String {
        format!("~/.ssh/{}", self.name)
    }

    pub fn public_line(&self) -> Option<String> {
        if self.blob.is_empty() {
            return None;
        }
        let comment: String =
            self.comment.chars().filter(|c| c.is_ascii_alphanumeric() || "@._-+ ".contains(*c)).collect();
        Some(format!("{} {} {}", self.algorithm, STANDARD.encode(&self.blob), comment.trim()).trim_end().to_string())
    }

    pub fn delete(&self) -> std::io::Result<()> {
        for path in [&self.private, &self.public].into_iter().flatten() {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }

    pub fn add_to_agent(&self) -> Option<Profile> {
        let path = self.private.as_ref()?;
        Some(tool(format!("Agente: {}", self.name), "ssh-add", vec![path_arg(path)]))
    }

    pub fn change_passphrase(&self) -> Option<Profile> {
        let path = self.private.as_ref()?;
        Some(tool(format!("Senha: {}", self.name), "ssh-keygen", vec!["-p".into(), "-f".into(), path_arg(path)]))
    }

    pub fn install_on(&self, target: &str) -> Result<Profile, String> {
        let script = self.install_script().ok_or("Esta chave não tem a parte pública.")?;
        let mut profile = Profile::ssh_quick(target).ok_or("Informe o servidor: usuario@host:porta.")?;
        profile.name = format!("Enviar chave: {}", target.trim());
        let ProfileKind::Ssh { host, user, extra_args, .. } = &mut profile.kind else {
            return Err("Servidor inválido.".into());
        };
        let first = user.as_ref().unwrap_or(host);
        if first.starts_with('-') || target.trim().contains(char::is_whitespace) {
            return Err("Servidor inválido.".into());
        }
        extra_args.push("-T".into());
        profile.remote_command = Some(script);
        Ok(profile)
    }

    fn install_script(&self) -> Option<String> {
        let line = self.public_line()?;
        let blob = STANDARD.encode(&self.blob);
        let file = "~/.ssh/authorized_keys";
        Some(format!(
            "umask 077; mkdir -p ~/.ssh && touch {file} && \
             if grep -qF '{blob}' {file}; then echo 'A chave ja estava autorizada.'; else \
             if tail -c1 {file} | grep -q .; then echo >> {file}; fi; \
             echo '{line}' >> {file} && echo 'Chave autorizada.'; fi"
        ))
    }
}

pub fn generate(dir: &Path, name: &str, comment: &str, kind: KeyType) -> Result<Profile, String> {
    let name = name.trim();
    let valid = name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if name.is_empty() || !valid || name.starts_with(['-', '.']) || name.ends_with(".pub") {
        return Err("Use só letras, números, ponto, hífen e sublinhado no nome da chave.".into());
    }
    if ["config", "known_hosts", "authorized_keys", "environment", "rc"].contains(&name) {
        return Err(format!("\"{name}\" é um arquivo do próprio ssh. Escolha outro nome."));
    }
    let path = dir.join(name);
    if path.exists() || dir.join(format!("{name}.pub")).exists() {
        return Err(format!("Já existe um arquivo \"{name}\" em {}.", dir.display()));
    }
    create_dir(dir).map_err(|err| format!("Não foi possível criar {}: {err}", dir.display()))?;
    let mut args: Vec<String> = match kind {
        KeyType::Ed25519 => vec!["-t".into(), "ed25519".into()],
        KeyType::Rsa4096 => vec!["-t".into(), "rsa".into(), "-b".into(), "4096".into()],
    };
    args.extend(["-f".into(), path_arg(&path)]);
    if !comment.trim().is_empty() {
        args.extend(["-C".into(), comment.trim().into()]);
    }
    Ok(tool(format!("Gerar chave: {name}"), "ssh-keygen", args))
}

fn create_dir(dir: &Path) -> std::io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn path_arg(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn tool(name: String, program: &str, args: Vec<String>) -> Profile {
    let program = if cfg!(windows) { format!("{program}.exe") } else { program.to_string() };
    Profile {
        name,
        cwd: None,
        env: HashMap::new(),
        kind: ProfileKind::Local { command: Some(program), args },
        detected: false,
        remote_command: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn keygen(dir: &Path, name: &str, args: &[&str]) {
        let status = Command::new("ssh-keygen").args(["-q", "-f"]).arg(dir.join(name)).args(args).status().unwrap();
        assert!(status.success());
    }

    fn real_fingerprint(dir: &Path, name: &str) -> String {
        let out = Command::new("ssh-keygen").arg("-lf").arg(dir.join(name)).output().unwrap();
        String::from_utf8(out.stdout).unwrap().split_whitespace().nth(1).unwrap().to_string()
    }

    #[test]
    fn lists_keys_like_ssh_keygen() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        keygen(dir, "a_ed", &["-t", "ed25519", "-N", "", "-C", "eu@casa"]);
        keygen(dir, "b_rsa", &["-t", "rsa", "-b", "2048", "-N", "segredo"]);
        keygen(dir, "c_pem", &["-t", "ecdsa", "-b", "256", "-m", "PEM", "-N", "segredo"]);
        keygen(dir, "d_sem_pub", &["-t", "ed25519", "-N", ""]);
        std::fs::remove_file(dir.join("d_sem_pub.pub")).unwrap();
        std::fs::write(dir.join("config"), "Host x\n").unwrap();
        std::fs::write(dir.join("known_hosts"), "x ssh-ed25519 AAAA\n").unwrap();
        std::fs::write(dir.join("quebrada.pub"), "ssh-ed25519 lixo\n").unwrap();

        let keys = list(dir);
        let summary: Vec<_> = keys.iter().map(|k| (k.name.as_str(), k.kind.as_str(), k.encrypted)).collect();
        assert_eq!(
            summary,
            [
                ("a_ed", "Ed25519", Some(false)),
                ("b_rsa", "RSA 2048", Some(true)),
                ("c_pem", "ECDSA 256", Some(true)),
                ("d_sem_pub", "Ed25519", Some(false)),
            ]
        );
        assert_eq!(keys[0].comment, "eu@casa");
        for key in &keys {
            assert_eq!(key.fingerprint, real_fingerprint(dir, &key.name), "{}", key.name);
        }
        let public = std::fs::read_to_string(dir.join("a_ed.pub")).unwrap();
        assert_eq!(keys[0].public_line().unwrap(), public.trim());

        keys[0].delete().unwrap();
        assert!(!dir.join("a_ed").exists() && !dir.join("a_ed.pub").exists());
        assert_eq!(list(dir).len(), 3);
    }

    #[test]
    fn generate_validates_name() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("novo");
        for bad in ["", "-x", ".x", "a/b", "../x", "a b", "config", "x.pub", "a;b"] {
            assert!(generate(&dir, bad, "", KeyType::Ed25519).is_err(), "{bad}");
        }
        let profile = generate(&dir, "trabalho", "eu@casa", KeyType::Rsa4096).unwrap();
        let (_, args) = profile.command().unwrap();
        assert_eq!(args[..5], ["-t", "rsa", "-b", "4096", "-f"]);
        assert_eq!(args[6..], ["-C", "eu@casa"]);
        std::fs::write(dir.join("trabalho"), "").unwrap();
        assert!(generate(&dir, "trabalho", "", KeyType::Ed25519).is_err());
    }

    #[test]
    fn install_target_is_checked() {
        let tmp = tempfile::tempdir().unwrap();
        keygen(tmp.path(), "k", &["-t", "ed25519", "-N", ""]);
        let key = &list(tmp.path())[0];
        for bad in ["", "-oProxyCommand=x", "a b", "-l@host"] {
            assert!(key.install_on(bad).is_err(), "{bad}");
        }
        let (_, args) = key.install_on("root@10.0.0.5:2222").unwrap().command().unwrap();
        assert_eq!(args[..4], ["-p", "2222", "-T", "root@10.0.0.5"]);
        assert_eq!(args.len(), 5);
    }

    #[cfg(unix)]
    #[test]
    fn install_script_is_idempotent() {
        let tmp = tempfile::tempdir().unwrap();
        keygen(tmp.path(), "k", &["-t", "ed25519", "-N", "", "-C", "a'; touch $HOME/invadido; '"]);
        let key = &list(tmp.path())[0];
        let home = tmp.path().join("home");
        std::fs::create_dir_all(home.join(".ssh")).unwrap();
        let file = home.join(".ssh/authorized_keys");
        std::fs::write(&file, "ssh-ed25519 AAAAantiga sem-quebra").unwrap();
        for _ in 0..2 {
            let status =
                Command::new("sh").arg("-c").arg(key.install_script().unwrap()).env("HOME", &home).status().unwrap();
            assert!(status.success());
        }
        let text = std::fs::read_to_string(&file).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines, ["ssh-ed25519 AAAAantiga sem-quebra", key.public_line().unwrap().as_str()]);
        assert!(!home.join("invadido").exists());
    }
}
