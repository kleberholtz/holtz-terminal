use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub font_family: String,
    pub font_size: f32,
    pub line_height: f32,
    pub scrollback: usize,
    pub default_profile: Option<String>,
    pub detect_wsl: bool,
    pub detect_ssh_config: bool,
    pub theme: Theme,
    pub shortcuts: BTreeMap<String, Vec<String>>,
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
            shortcuts: BTreeMap::new(),
            profiles: vec![Profile {
                name: default_local_name().into(),
                cwd: None,
                env: HashMap::new(),
                kind: ProfileKind::Local {
                    command: None,
                    args: vec![],
                },
                detected: false,
                remote_command: None,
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
    #[serde(skip)]
    pub detected: bool,
    #[serde(skip)]
    pub remote_command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ProfileKind {
    Local {
        #[serde(default)]
        command: Option<String>,
        #[serde(default)]
        args: Vec<String>,
    },
    Wsl {
        #[serde(default)]
        distro: Option<String>,
        #[serde(default)]
        user: Option<String>,
    },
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
            detected: false,
            remote_command: None,
        })
    }

    pub fn icon(&self) -> &'static str {
        match self.kind {
            ProfileKind::Local { .. } => ">_",
            ProfileKind::Wsl { .. } => "WSL",
            ProfileKind::Ssh { .. } => "SSH",
        }
    }

    pub fn command(&self) -> Option<(String, Vec<String>)> {
        match &self.kind {
            ProfileKind::Local { command, args } => match command {
                Some(cmd) => Some((cmd.clone(), args.clone())),
                None if cfg!(windows) => Some((windows_default_shell(), vec!["-NoLogo".into()])),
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
                args.extend(self.remote_command.clone());
                Some((ssh_program(), args))
            }
        }
    }
}

#[cfg(windows)]
fn windows_default_shell() -> String {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub background: String,
    pub foreground: String,
    pub cursor: String,
    pub selection: String,
    pub ansi: Vec<String>,
}

impl Default for Theme {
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

fn scheme(bg: &str, fg: &str, cursor: &str, selection: &str, ansi: [&str; 16]) -> Theme {
    Theme {
        background: bg.into(),
        foreground: fg.into(),
        cursor: cursor.into(),
        selection: selection.into(),
        ansi: ansi.map(String::from).to_vec(),
    }
}

pub fn color_schemes() -> Vec<(&'static str, Theme)> {
    vec![
        ("Campbell", Theme::default()),
        (
            "One Half Dark",
            scheme("#282c34", "#dcdfe4", "#ffffff", "#474e5d", [
                "#282c34", "#e06c75", "#98c379", "#e5c07b", "#61afef", "#c678dd", "#56b6c2",
                "#dcdfe4", "#5a6374", "#e06c75", "#98c379", "#e5c07b", "#61afef", "#c678dd",
                "#56b6c2", "#dcdfe4",
            ]),
        ),
        (
            "Dracula",
            scheme("#282a36", "#f8f8f2", "#f8f8f2", "#44475a", [
                "#21222c", "#ff5555", "#50fa7b", "#f1fa8c", "#bd93f9", "#ff79c6", "#8be9fd",
                "#f8f8f2", "#6272a4", "#ff6e6e", "#69ff94", "#ffffa5", "#d6acff", "#ff92df",
                "#a4ffff", "#ffffff",
            ]),
        ),
        (
            "Solarized Dark",
            scheme("#002b36", "#839496", "#ffffff", "#274642", [
                "#002b36", "#dc322f", "#859900", "#b58900", "#268bd2", "#d33682", "#2aa198",
                "#eee8d5", "#073642", "#cb4b16", "#586e75", "#657b83", "#839496", "#6c71c4",
                "#93a1a1", "#fdf6e3",
            ]),
        ),
        (
            "Tango Dark",
            scheme("#000000", "#d3d7cf", "#ffffff", "#3a4a5e", [
                "#000000", "#cc0000", "#4e9a06", "#c4a000", "#3465a4", "#75507b", "#06989a",
                "#d3d7cf", "#555753", "#ef2929", "#8ae234", "#fce94f", "#729fcf", "#ad7fa8",
                "#34e2e2", "#eeeeec",
            ]),
        ),
        (
            "One Half Light",
            scheme("#fafafa", "#383a42", "#4f525d", "#bfceff", [
                "#383a42", "#e45649", "#50a14f", "#c18301", "#0184bc", "#a626a4", "#0997b3",
                "#fafafa", "#4f525d", "#df6c75", "#98c379", "#e4c07a", "#61afef", "#c577dd",
                "#56b5c1", "#ffffff",
            ]),
        ),
    ]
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
    pub fn load() -> Config {
        let mut config = match Self::load_file() {
            Ok(c) => c,
            Err(err) => {
                log::warn!("usando configuração padrão: {err:#}");
                let path = config_path();
                if path.exists() {
                    std::fs::copy(&path, path.with_extension("json.bak")).ok();
                }
                Config::default()
            }
        };
        if config.profiles.is_empty() {
            config.profiles = Config::default().profiles;
        }
        config.with_detected_profiles()
    }

    pub fn with_detected_profiles(mut self) -> Config {
        self.profiles.retain(|p| !p.detected);
        if self.detect_wsl {
            push_missing(&mut self.profiles, detect_wsl_distros());
        }
        if self.detect_ssh_config {
            push_missing(&mut self.profiles, detect_ssh_hosts());
        }
        self
    }

    pub fn save(&self) -> Result<()> {
        let mut config = self.clone();
        config.profiles.retain(|p| !p.detected);
        let path = config_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        std::fs::write(&path, serde_json::to_string_pretty(&config)?)
            .with_context(|| format!("gravando {}", path.display()))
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
            detected: true,
            remote_command: None,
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
            detected: true,
            remote_command: None,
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
    fn detected_profiles_are_not_saved() {
        let mut config = Config::default();
        let mut wsl = Profile::ssh_quick("x").unwrap();
        wsl.detected = true;
        config.profiles.push(wsl);
        let mut saved = config.clone();
        saved.profiles.retain(|p| !p.detected);
        let json = serde_json::to_string(&saved).unwrap();
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back.profiles.len(), 1);
        assert!(!back.profiles[0].detected);
    }

    #[test]
    fn schemes_have_16_colors() {
        for (name, theme) in color_schemes() {
            assert_eq!(theme.ansi.len(), 16, "{name}");
            assert!(parse_hex(&theme.background).is_some(), "{name}");
        }
    }

    #[test]
    fn profile_json_roundtrip() {
        let json = r#"{"name":"prod","type":"ssh","host":"prod.example","user":"deploy","port":22}"#;
        let p: Profile = serde_json::from_str(json).unwrap();
        assert!(matches!(p.kind, ProfileKind::Ssh { .. }));
    }
}
