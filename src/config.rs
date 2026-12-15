//! Configurações do terminal: fonte, tema e perfis (local, WSL, SSH).
//!
//! O arquivo fica em `<config_dir>/holtz-terminal/settings.json` e é criado
//! com valores padrão na primeira execução. Perfis de WSL (no Windows) e de
//! hosts do `~/.ssh/config` são detectados automaticamente e adicionados à
//! lista, sem precisar estar no arquivo.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub font_family: String,
    pub font_size: f32,
    /// Multiplicador da altura da linha em relação ao tamanho da fonte.
    pub line_height: f32,
    pub scrollback: usize,
    /// Nome do perfil aberto por Ctrl+Shift+T e ao iniciar.
    pub default_profile: Option<String>,
    /// Detecta distros WSL (apenas no Windows).
    pub detect_wsl: bool,
    /// Lê `~/.ssh/config` e cria um perfil para cada `Host` sem curinga.
    pub detect_ssh_config: bool,
    pub theme: Theme,
    pub profiles: Vec<Profile>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            font_family: default_font_family().into(),
            font_size: 14.0,
            line_height: 1.25,
            scrollback: 10_000,
            default_profile: None,
            detect_wsl: true,
            detect_ssh_config: true,
            theme: Theme::default(),
            profiles: vec![Profile {
                name: default_local_name().into(),
                cwd: None,
                env: HashMap::new(),
                kind: ProfileKind::Local {
                    command: None,
                    args: vec![],
                },
            }],
        }
    }
}

fn default_font_family() -> &'static str {
    if cfg!(windows) {
        "Cascadia Mono"
    } else if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "DejaVu Sans Mono"
    }
}

fn default_local_name() -> &'static str {
    if cfg!(windows) { "PowerShell" } else { "Shell local" }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub env: HashMap<String, String>,
    #[serde(flatten)]
    pub kind: ProfileKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ProfileKind {
    /// Shell local. Sem `command`, usa `$SHELL` (Unix) ou PowerShell (Windows).
    Local {
        #[serde(default)]
        command: Option<String>,
        #[serde(default)]
        args: Vec<String>,
    },
    /// Distro do WSL. Sem `distro`, abre a distro padrão.
    Wsl {
        #[serde(default)]
        distro: Option<String>,
        #[serde(default)]
        user: Option<String>,
    },
    /// Conexão SSH usando o cliente OpenSSH do sistema (respeita
    /// `~/.ssh/config`, agente e chaves).
    Ssh {
        host: String,
        #[serde(default)]
        user: Option<String>,
        #[serde(default)]
        port: Option<u16>,
        #[serde(default)]
        identity_file: Option<String>,
        #[serde(default)]
        extra_args: Vec<String>,
    },
}

impl Profile {
    pub fn ssh_quick(target: &str) -> Option<Profile> {
        let target = target.trim();
        if target.is_empty() {
            return None;
        }
        // Aceita "user@host", "host:port" e "user@host:port".
        let (user, rest) = match target.rsplit_once('@') {
            Some((u, r)) => (Some(u.to_string()), r),
            None => (None, target),
        };
        let (host, port) = match rest.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => match p.parse::<u16>() {
                Ok(port) => (h.to_string(), Some(port)),
                Err(_) => (rest.to_string(), None),
            },
            _ => (rest.to_string(), None),
        };
        if host.is_empty() {
            return None;
        }
        Some(Profile {
            name: target.to_string(),
            cwd: None,
            env: HashMap::new(),
            kind: ProfileKind::Ssh {
                host,
                user,
                port,
                identity_file: None,
                extra_args: vec![],
            },
        })
    }

    pub fn icon(&self) -> &'static str {
        match self.kind {
            ProfileKind::Local { .. } => ">_",
            ProfileKind::Wsl { .. } => "WSL",
            ProfileKind::Ssh { .. } => "SSH",
        }
    }

    /// Programa e argumentos que serão executados dentro do PTY.
    pub fn command(&self) -> Option<(String, Vec<String>)> {
        match &self.kind {
            ProfileKind::Local { command, args } => match command {
                Some(cmd) => Some((cmd.clone(), args.clone())),
                None if cfg!(windows) => Some((windows_default_shell(), vec!["-NoLogo".into()])),
                // Em Unix, `None` faz o alacritty usar o shell de login do usuário.
                None => None,
            },
            ProfileKind::Wsl { distro, user } => {
                let mut args = Vec::new();
                if let Some(d) = distro {
                    args.extend(["-d".to_string(), d.clone()]);
                }
                if let Some(u) = user {
                    args.extend(["-u".to_string(), u.clone()]);
                }
                args.extend(["--cd".to_string(), "~".to_string()]);
                Some(("wsl.exe".into(), args))
            }
            ProfileKind::Ssh {
                host,
                user,
                port,
                identity_file,
                extra_args,
            } => {
                let mut args = Vec::new();
                if let Some(p) = port {
                    args.extend(["-p".to_string(), p.to_string()]);
                }
                if let Some(i) = identity_file {
                    args.extend(["-i".to_string(), expand_tilde(i)]);
                }
                args.extend(extra_args.iter().cloned());
                args.push(match user {
                    Some(u) => format!("{u}@{host}"),
                    None => host.clone(),
                });
                Some((ssh_program(), args))
            }
        }
    }
}

#[cfg(windows)]
fn windows_default_shell() -> String {
    // Prefere o PowerShell 7 se estiver no PATH.
    if which_in_path("pwsh.exe") {
        "pwsh.exe".into()
    } else {
        "powershell.exe".into()
    }
}

#[cfg(not(windows))]
fn windows_default_shell() -> String {
    "sh".into()
}

#[cfg(windows)]
fn which_in_path(exe: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|p| p.join(exe).is_file()))
        .unwrap_or(false)
}

fn ssh_program() -> String {
    if cfg!(windows) { "ssh.exe".into() } else { "ssh".into() }
}

fn expand_tilde(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest).to_string_lossy().into_owned();
    }
    path.to_string()
}

/// Cores no formato `#rrggbb`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub background: String,
    pub foreground: String,
    pub cursor: String,
    pub selection: String,
    /// As 16 cores ANSI: 8 normais seguidas de 8 brilhantes.
    pub ansi: Vec<String>,
}

impl Default for Theme {
    /// Esquema "Campbell", o padrão do Windows Terminal.
    fn default() -> Self {
        Self {
            background: "#0c0c0c".into(),
            foreground: "#cccccc".into(),
            cursor: "#ffffff".into(),
            selection: "#264f78".into(),
            ansi: [
                "#0c0c0c", "#c50f1f", "#13a10e", "#c19c00", "#0037da", "#881798", "#3a96dd",
                "#cccccc", "#767676", "#e74856", "#16c60c", "#f9f1a5", "#3b78ff", "#b4009e",
                "#61d6d6", "#f2f2f2",
            ]
            .map(String::from)
            .to_vec(),
        }
    }
}

pub fn parse_hex(s: &str) -> Option<u32> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    u32::from_str_radix(s, 16).ok()
}

pub fn config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("holtz-terminal")
        .join("settings.json")
}

impl Config {
    /// Carrega o arquivo de configuração, criando-o se não existir, e
    /// acrescenta os perfis detectados automaticamente.
    pub fn load() -> Config {
        let mut config = match Self::load_file() {
            Ok(c) => c,
            Err(err) => {
                log::warn!("usando configuração padrão: {err:#}");
                Config::default()
            }
        };
        if config.profiles.is_empty() {
            config.profiles = Config::default().profiles;
        }
        if config.detect_wsl {
            let distros = detect_wsl_distros();
            push_missing(&mut config.profiles, distros);
        }
        if config.detect_ssh_config {
            let hosts = detect_ssh_hosts();
            push_missing(&mut config.profiles, hosts);
        }
        config
    }

    fn load_file() -> Result<Config> {
        let path = config_path();
        if !path.exists() {
            let config = Config::default();
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).ok();
            }
            std::fs::write(&path, serde_json::to_string_pretty(&config)?)
                .with_context(|| format!("criando {}", path.display()))?;
            return Ok(config);
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("lendo {}", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("interpretando {}", path.display()))
    }

    pub fn default_profile(&self) -> &Profile {
        self.default_profile
            .as_ref()
            .and_then(|name| self.profiles.iter().find(|p| &p.name == name))
            .unwrap_or(&self.profiles[0])
    }
}

fn push_missing(profiles: &mut Vec<Profile>, detected: Vec<Profile>) {
    for profile in detected {
        if !profiles.iter().any(|p| p.name == profile.name) {
            profiles.push(profile);
        }
    }
}

/// Lista as distros instaladas com `wsl.exe -l -q` (saída em UTF‑16LE).
fn detect_wsl_distros() -> Vec<Profile> {
    if !cfg!(windows) {
        return vec![];
    }
    let mut cmd = std::process::Command::new("wsl.exe");
    cmd.args(["-l", "-q"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let Ok(output) = cmd.output() else {
        return vec![];
    };
    if !output.status.success() {
        return vec![];
    }
    let text = decode_wsl_output(&output.stdout);
    text.lines()
        .map(|l| l.trim().trim_matches('\0'))
        .filter(|l| !l.is_empty() && !l.starts_with("docker-desktop"))
        .map(|distro| Profile {
            name: distro.to_string(),
            cwd: None,
            env: HashMap::new(),
            kind: ProfileKind::Wsl {
                distro: Some(distro.to_string()),
                user: None,
            },
        })
        .collect()
}

fn decode_wsl_output(bytes: &[u8]) -> String {
    let looks_utf16 = bytes.len() >= 2 && bytes.iter().skip(1).step_by(2).all(|b| *b == 0);
    if looks_utf16 {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Cria um perfil SSH para cada `Host` concreto (sem `*` ou `?`) do
/// `~/.ssh/config`. O próprio `ssh` resolve usuário, porta e chave.
fn detect_ssh_hosts() -> Vec<Profile> {
    let Some(home) = dirs::home_dir() else {
        return vec![];
    };
    let Ok(text) = std::fs::read_to_string(home.join(".ssh").join("config")) else {
        return vec![];
    };
    parse_ssh_config_hosts(&text)
        .into_iter()
        .map(|host| Profile {
            name: format!("ssh {host}"),
            cwd: None,
            env: HashMap::new(),
            kind: ProfileKind::Ssh {
                host,
                user: None,
                port: None,
                identity_file: None,
                extra_args: vec![],
            },
        })
        .collect()
}

fn parse_ssh_config_hosts(text: &str) -> Vec<String> {
    let mut hosts = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let mut parts = line.splitn(2, |c: char| c.is_whitespace() || c == '=');
        let Some(key) = parts.next() else { continue };
        if !key.eq_ignore_ascii_case("host") {
            continue;
        }
        let Some(values) = parts.next() else { continue };
        for host in values.split_whitespace() {
            if host.contains(['*', '?', '!']) || hosts.iter().any(|h| h == host) {
                continue;
            }
            hosts.push(host.to_string());
        }
    }
    hosts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_ssh_target() {
        let p = Profile::ssh_quick("root@10.0.0.1:2222").unwrap();
        match p.kind {
            ProfileKind::Ssh { host, user, port, .. } => {
                assert_eq!(host, "10.0.0.1");
                assert_eq!(user.as_deref(), Some("root"));
                assert_eq!(port, Some(2222));
            }
            _ => panic!(),
        }
        let p = Profile::ssh_quick("server").unwrap();
        assert_eq!(p.command().unwrap().1, vec!["server".to_string()]);
        assert!(Profile::ssh_quick("  ").is_none());
    }

    #[test]
    fn ssh_config_hosts() {
        let cfg = "Host *\n  User x\nHost web db\n  HostName 1.2.3.4\nhost=bastion\nHost dev-*\n";
        assert_eq!(parse_ssh_config_hosts(cfg), vec!["web", "db", "bastion"]);
    }

    #[test]
    fn wsl_utf16() {
        let bytes: Vec<u8> = "Ubuntu\r\n"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        assert_eq!(decode_wsl_output(&bytes).trim(), "Ubuntu");
    }

    #[test]
    fn profile_json_roundtrip() {
        let json = r#"{"name":"prod","type":"ssh","host":"prod.example","user":"deploy","port":22}"#;
        let p: Profile = serde_json::from_str(json).unwrap();
        assert!(matches!(p.kind, ProfileKind::Ssh { .. }));
    }
}
