#![allow(dead_code)]
use crate::orbit::backend::BackendKind;
use crate::orbit::direct_settings::DirectApiSettings;
use crate::ui::tos::ApiProvider;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentAvailability {
    Ready,
    NeedsAuth,
    NotInstalled,
}

impl AgentAvailability {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Ready => "●",
            Self::NeedsAuth => "▲",
            Self::NotInstalled => "○",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::NeedsAuth => "Needs auth",
            Self::NotInstalled => "Not installed",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AgentStatus {
    pub kind: BackendKind,
    pub binary_name: &'static str,
    pub availability: AgentAvailability,
    pub detail: String,
    pub install_hint: &'static str,
    pub auth_hint: &'static str,
}

#[derive(Debug, Clone, Default)]
pub struct AgentRegistry {
    pub statuses: Vec<AgentStatus>,
}

impl AgentRegistry {
    pub fn detect(agy_bin: &str, claude_bin: &str, codex_bin: &str, kimi_bin: &str, ollama_addr: &str) -> Self {
        let statuses = vec![
            detect_agy(agy_bin),
            detect_claude(claude_bin),
            detect_codex(codex_bin),
            detect_kimi(kimi_bin),
            detect_local(ollama_addr, true),
        ];
        Self { statuses }.with_direct_apis()
    }

    /// Non-network agent detection (skips the blocking Ollama TCP connect timeout) so the UI
    /// thread never stalls on startup, new tabs, or session switches.
    pub fn detect_fast(agy_bin: &str, claude_bin: &str, codex_bin: &str, kimi_bin: &str, ollama_addr: &str) -> Self {
        let statuses = vec![
            detect_agy(agy_bin),
            detect_claude(claude_bin),
            detect_codex(codex_bin),
            detect_kimi(kimi_bin),
            detect_local(ollama_addr, false),
        ];
        Self { statuses }.with_direct_apis()
    }

    /// An agent with its direct API on needs neither its CLI nor a sign-in.
    fn with_direct_apis(mut self) -> Self {
        let settings = DirectApiSettings::load();
        for status in &mut self.statuses {
            let provider = ApiProvider::from_backend(status.kind);
            if settings.entry(provider).is_ready(provider) {
                status.availability = AgentAvailability::Ready;
                status.detail = format!("Direct API: {}", settings.entry(provider).effective_model(provider));
            }
        }
        self
    }

    pub fn get(&self, kind: BackendKind) -> Option<&AgentStatus> {
        self.statuses.iter().find(|s| s.kind == kind)
    }

    pub fn is_installed(&self, kind: BackendKind) -> bool {
        self.get(kind)
            .map(|s| s.availability != AgentAvailability::NotInstalled)
            .unwrap_or(false)
    }

    pub fn first_available(&self) -> Option<BackendKind> {
        self.statuses
            .iter()
            .find(|s| s.availability == AgentAvailability::Ready)
            .or_else(|| {
                self.statuses
                    .iter()
                    .find(|s| s.availability == AgentAvailability::NeedsAuth)
            })
            .map(|s| s.kind)
    }
}

pub fn find_on_path(bin: &str) -> Option<PathBuf> {
    let p = PathBuf::from(bin);
    if p.is_file() {
        return Some(p);
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(bin);
        if cand.is_file() {
            return Some(cand);
        }
        #[cfg(target_os = "windows")]
        {
            for ext in ["exe", "cmd", "bat"] {
                let with_ext = dir.join(format!("{bin}.{ext}"));
                if with_ext.is_file() {
                    return Some(with_ext);
                }
            }
        }
    }
    None
}

fn detect_agy(bin: &str) -> AgentStatus {
    let found = find_on_path(bin);
    let home = crate::storage::home();
    let has_auth = home
        .as_ref()
        .map(|h| {
            h.join(".gemini").join("antigravity-cli").exists()
                || std::env::var("GEMINI_API_KEY").is_ok()
        })
        .unwrap_or(false);

    let (availability, detail) = match found {
        None => (
            AgentAvailability::NotInstalled,
            "Binary `agy` not found on PATH".to_string(),
        ),
        Some(p) if has_auth => (AgentAvailability::Ready, p.to_string_lossy().to_string()),
        Some(p) => (
            AgentAvailability::NeedsAuth,
            format!("{} (run Auth to log in)", p.display()),
        ),
    };

    AgentStatus {
        kind: BackendKind::Agy,
        binary_name: "agy",
        availability,
        detail,
        #[cfg(target_os = "windows")]
        install_hint: "Install Antigravity CLI (see antigravity docs)",
        #[cfg(not(target_os = "windows"))]
        install_hint: "Install Antigravity CLI (Linux binary / package)",
        auth_hint: "agy acp --login",
    }
}

fn detect_claude(bin: &str) -> AgentStatus {
    let found = find_on_path(bin);
    let home = crate::storage::home();
    let has_auth = std::env::var("ANTHROPIC_API_KEY").is_ok()
        || home
            .as_ref()
            .map(|h| h.join(".claude").join(".credentials.json").exists())
            .unwrap_or(false);

    let (availability, detail) = match found {
        None => (
            AgentAvailability::NotInstalled,
            "Binary `claude` not found on PATH".to_string(),
        ),
        Some(p) if has_auth => (AgentAvailability::Ready, p.to_string_lossy().to_string()),
        Some(p) => (
            AgentAvailability::NeedsAuth,
            format!("{} (press a to authenticate)", p.display()),
        ),
    };

    AgentStatus {
        kind: BackendKind::Claude,
        binary_name: "claude",
        availability,
        detail,
        #[cfg(target_os = "windows")]
        install_hint: "npm install -g @anthropic-ai/claude-code",
        #[cfg(not(target_os = "windows"))]
        install_hint: "npm install -g @anthropic-ai/claude-code",
        auth_hint: "claude setup-token (or interactive login)",
    }
}

fn detect_codex(bin: &str) -> AgentStatus {
    let found = find_on_path(bin);
    let home = crate::storage::home();
    let has_auth = std::env::var("OPENAI_API_KEY").is_ok()
        || home
            .as_ref()
            .map(|h| h.join(".codex").join("auth.json").exists())
            .unwrap_or(false);

    let (availability, detail) = match found {
        None => (
            AgentAvailability::NotInstalled,
            "Binary `codex` not found on PATH".to_string(),
        ),
        Some(p) if has_auth => (AgentAvailability::Ready, p.to_string_lossy().to_string()),
        Some(p) => (
            AgentAvailability::NeedsAuth,
            format!("{} (press a to run `codex login`)", p.display()),
        ),
    };

    AgentStatus {
        kind: BackendKind::Codex,
        binary_name: "codex",
        availability,
        detail,
        install_hint: "npm install -g @openai/codex",
        auth_hint: "codex login",
    }
}

fn detect_kimi(bin: &str) -> AgentStatus {
    let found = find_on_path(bin);
    let has_auth = std::env::var("KIMI_API_KEY").is_ok()
        || crate::storage::home()
            .is_some_and(|home| home.join(".kimi-code").join("config.toml").exists());
    let (availability, detail) = match found {
        None => (
            AgentAvailability::NotInstalled,
            "Binary `kimi` not found on PATH".to_string(),
        ),
        Some(path) if has_auth => (AgentAvailability::Ready, path.to_string_lossy().into_owned()),
        Some(path) => (
            AgentAvailability::NeedsAuth,
            format!("{} (open the Kimi TUI and run /login)", path.display()),
        ),
    };
    AgentStatus {
        kind: BackendKind::Kimi,
        binary_name: "kimi",
        availability,
        detail,
        install_hint: "npm install -g --force @moonshot-ai/kimi-code",
        auth_hint: "Open the Kimi TUI and run /login, or configure a direct API key",
    }
}

fn detect_local(ollama_addr: &str, probe_tcp: bool) -> AgentStatus {
    let ollama = find_on_path("ollama");
    let coder = find_on_path("coder");
    let reachable = if probe_tcp {
        std::net::TcpStream::connect_timeout(
            &ollama_addr
                .trim_start_matches("http://")
                .trim_end_matches('/')
                .parse()
                .unwrap_or_else(|_| std::net::SocketAddr::from(([127, 0, 0, 1], 11434))),
            std::time::Duration::from_millis(80),
        )
        .is_ok()
    } else {
        false
    };

    let (availability, detail) = if reachable {
        (
            AgentAvailability::Ready,
            format!("Ollama active at {ollama_addr}"),
        )
    } else if let Some(p) = ollama.or(coder).or_else(|| find_on_path("zimg")) {
        (
            AgentAvailability::Ready,
            format!("{} (local GPU, no auth needed)", p.display()),
        )
    } else {
        (
            AgentAvailability::NotInstalled,
            "No ollama, coder or zimg found on PATH".to_string(),
        )
    };

    AgentStatus {
        kind: BackendKind::Local,
        binary_name: "ollama",
        availability,
        detail,
        #[cfg(target_os = "windows")]
        install_hint: "winget install Ollama.Ollama",
        #[cfg(not(target_os = "windows"))]
        install_hint: "Install Ollama (https://ollama.com/download/linux)",
        auth_hint: "ollama pull gemma4:12b (no login required)",
    }
}

/// Interactive terminal command to authenticate an engine (runs with raw mode temporarily suspended).
pub fn run_interactive_auth(kind: BackendKind, agy_bin: &str, claude_bin: &str, codex_bin: &str) -> String {
    let (program, args): (&str, Vec<&str>) = match kind {
        BackendKind::Agy => (agy_bin, vec!["acp", "--login"]),
        BackendKind::Claude => (claude_bin, vec!["auth", "login"]),
        BackendKind::Codex => (codex_bin, vec!["login"]),
        BackendKind::Kimi => ("kimi", vec![]),
        BackendKind::Local => ("ollama", vec!["pull", "gemma4:12b"]),
    };

    println!("\n[Orbit Deck] Running: {} {}\n", program, args.join(" "));
    let res = Command::new(program)
        .args(&args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status();

    match res {
        Ok(s) if s.success() => format!("{} auth/setup completed", kind.label()),
        Ok(s) => format!("{} auth exited with code {}", kind.label(), s.code().unwrap_or(1)),
        Err(e) => format!("Could not launch `{program}`: {e}"),
    }
}

/// Interactive terminal command to install a missing engine (runs with raw mode temporarily suspended).
pub fn run_interactive_install(kind: BackendKind) -> String {
    let (program, args): (&str, Vec<&str>) = match kind {
        BackendKind::Claude => {
            #[cfg(target_os = "windows")]
            {
                ("cmd", vec!["/C", "npm install -g @anthropic-ai/claude-code"])
            }
            #[cfg(not(target_os = "windows"))]
            {
                ("sh", vec!["-c", "npm install -g @anthropic-ai/claude-code"])
            }
        }
        BackendKind::Codex => {
            #[cfg(target_os = "windows")]
            {
                ("cmd", vec!["/C", "npm install -g @openai/codex"])
            }
            #[cfg(not(target_os = "windows"))]
            {
                ("sh", vec!["-c", "npm install -g @openai/codex"])
            }
        }
        BackendKind::Local => {
            #[cfg(target_os = "windows")]
            {
                (
                    "winget",
                    vec![
                        "install",
                        "--id",
                        "Ollama.Ollama",
                        "-e",
                        "--accept-source-agreements",
                        "--accept-package-agreements",
                    ],
                )
            }
            #[cfg(not(target_os = "windows"))]
            {
                ("sh", vec!["-c", "curl -fsSL https://ollama.com/install.sh | sh"])
            }
        }
        BackendKind::Kimi => {
            #[cfg(target_os = "windows")]
            {
                ("cmd", vec!["/C", "npm install -g --force @moonshot-ai/kimi-code@latest"])
            }
            #[cfg(not(target_os = "windows"))]
            {
                ("sh", vec!["-c", "npm install -g --force @moonshot-ai/kimi-code@latest"])
            }
        }
        BackendKind::Agy => {
            println!("\n[Orbit Deck] Antigravity (`agy`) must be installed from its official release package.");
            println!("Press Enter to return to Orbit Deck...");
            let mut buf = String::new();
            let _ = std::io::stdin().read_line(&mut buf);
            return "See Antigravity CLI docs to install `agy`".to_string();
        }
    };

    println!("\n[Orbit Deck] Installing {}: {} {}\n", kind.label(), program, args.join(" "));
    let res = Command::new(program)
        .args(&args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status();

    match res {
        Ok(s) if s.success() => format!("{} installed successfully", kind.label()),
        Ok(s) => format!(
            "{} installer exited with code {}",
            kind.label(),
            s.code().unwrap_or(1)
        ),
        Err(e) => format!("Could not launch installer `{program}`: {e}"),
    }
}
