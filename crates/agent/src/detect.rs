//! Detection of agent CLIs installed on the user's Mac.
//!
//! macOS GUI apps do not inherit the login shell `PATH`, so detection searches every `PATH`
//! entry followed by the usual per-user and Homebrew install locations.
//!
//! Sign-in detection is deliberately conservative: it only looks at local files and allowlisted
//! environment variable *names*, never reads credential stores or token values, and never touches
//! the network. When no reliable local signal exists for an agent it reports
//! [`SignInState::Ready`], exactly as before sign-in detection existed.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;

use ds_domain::AgentKind;

use crate::run::sanitised_command;

const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// Settings files larger than this are not inspected (sign-in is then reported as unknown).
const SETTINGS_MAX_BYTES: u64 = 1024 * 1024;

/// What local, non-secret signals say about an installed agent's sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SignInState {
    /// Signed in, or no reliable local check exists for this agent.
    #[default]
    Ready,
    /// The agent's own configuration shows no sign-in method at all.
    NotSignedIn,
    /// A sign-in may exist in a place Database Studio does not read (for example a `.env` file
    /// or the system keychain), so it cannot say either way.
    Unknown,
}

/// The overall state shown in the agent picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentReadiness {
    Ready,
    NotInstalled,
    NotSignedIn,
    UnknownSignIn,
}

impl AgentReadiness {
    /// Short pill label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::NotInstalled => "Not installed",
            Self::NotSignedIn => "Not signed in",
            Self::UnknownSignIn => "Sign-in unknown",
        }
    }
}

/// Result of looking for one agent CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedAgent {
    pub kind: AgentKind,
    /// Absolute path of the executable, or `None` when it was not found.
    pub path: Option<PathBuf>,
    /// First line of `<binary> --version`, when it could be read.
    pub version: Option<String>,
    /// Local sign-in signal; only meaningful when the agent is installed.
    pub sign_in: SignInState,
}

impl DetectedAgent {
    pub fn is_available(&self) -> bool {
        self.path.is_some()
    }

    pub fn readiness(&self) -> AgentReadiness {
        if !self.is_available() {
            return AgentReadiness::NotInstalled;
        }
        match self.sign_in {
            SignInState::Ready => AgentReadiness::Ready,
            SignInState::NotSignedIn => AgentReadiness::NotSignedIn,
            SignInState::Unknown => AgentReadiness::UnknownSignIn,
        }
    }

    /// Installed and not known to be signed out.
    pub fn is_ready(&self) -> bool {
        matches!(
            self.readiness(),
            AgentReadiness::Ready | AgentReadiness::UnknownSignIn
        )
    }

    /// What the user should do next, for agents that are not ready.
    pub fn remediation(&self) -> Option<String> {
        let bin = self.kind.binary_name();
        match self.readiness() {
            AgentReadiness::Ready => None,
            AgentReadiness::NotInstalled => Some(format!(
                "Install {} and sign in with its own CLI, then Re-scan.",
                self.kind.label()
            )),
            AgentReadiness::NotSignedIn => Some(match self.kind {
                AgentKind::GeminiCli => {
                    "Run `gemini` once in Terminal to choose a sign-in method, then Re-scan."
                        .to_string()
                }
                AgentKind::CodexCli => "Run `codex login` in Terminal, then Re-scan.".to_string(),
                AgentKind::Goose => {
                    "Run `goose configure` in Terminal to choose a provider, then Re-scan."
                        .to_string()
                }
                _ => format!("Run `{bin}` once in Terminal and sign in, then Re-scan."),
            }),
            AgentReadiness::UnknownSignIn => Some(format!(
                "Database Studio could not confirm the sign-in without reading credentials. If asking fails, run `{bin}` once in Terminal."
            )),
        }
    }
}

/// Inputs for [`sign_in_state_with`]: the home folder and which allowlisted environment
/// variables are set. Values are never captured, only presence.
#[derive(Debug, Clone, Default)]
pub struct SignInProbe {
    pub home: Option<PathBuf>,
    /// `CODEX_HOME`, when set.
    pub codex_home: Option<PathBuf>,
    /// `XDG_CONFIG_HOME`, when set (Goose keeps its `config.yaml` under it).
    pub xdg_config_home: Option<PathBuf>,
    /// Gemini CLI system settings files (outside the home folder).
    pub gemini_system_settings: Vec<PathBuf>,
    /// Names of allowlisted environment variables that are set and non-empty.
    pub env_present: Vec<String>,
}

/// Variables that can carry a sign-in for some agent. Only presence is recorded.
const SIGN_IN_ENV_VARS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_GENAI_USE_VERTEXAI",
    "GOOGLE_GENAI_USE_GCA",
    "GOOSE_PROVIDER",
];

impl SignInProbe {
    /// The probe for this process: `HOME`, `CODEX_HOME`, and allowlisted variable names.
    pub fn from_environment() -> Self {
        let present = |key: &str| std::env::var_os(key).is_some_and(|v| !v.is_empty());
        Self {
            home: std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|h| h.is_absolute()),
            codex_home: std::env::var_os("CODEX_HOME")
                .map(PathBuf::from)
                .filter(|h| h.is_absolute()),
            xdg_config_home: std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|h| h.is_absolute()),
            gemini_system_settings: vec![
                PathBuf::from("/Library/Application Support/GeminiCli/settings.json"),
                PathBuf::from("/Library/Application Support/GeminiCli/system-defaults.json"),
            ],
            env_present: SIGN_IN_ENV_VARS
                .iter()
                .filter(|k| present(k))
                .map(|k| (*k).to_string())
                .collect(),
        }
    }

    fn has_env(&self, key: &str) -> bool {
        self.env_present.iter().any(|k| k == key)
    }
}

/// Sign-in state for `kind` from cheap, local, non-secret signals.
///
/// - Gemini CLI: an auth type selected in its settings (`security.auth.selectedType` or the
///   older `selectedAuthType`) or an allowlisted Gemini/Google variable means Ready. A `.env`
///   file Gemini would load means Unknown (it may hold a key, and is never read). Otherwise
///   Not signed in: Gemini CLI refuses to run headless without an auth method.
/// - Codex CLI: `auth.json` in `CODEX_HOME` (default `~/.codex`) exists, or `OPENAI_API_KEY`
///   is set, means Ready (the file is never opened). A keyring credential store configured in
///   `config.toml` means Unknown. Otherwise Not signed in.
/// - Pi: `~/.pi/agent/auth.json` exists (never opened), or a provider key variable is set,
///   means Ready. Otherwise Unknown: Pi reads keys for many providers from the environment.
/// - Goose: `GOOSE_PROVIDER` is set, or its `config.yaml` names a `GOOSE_PROVIDER`, means
///   Ready. No config file means Not signed in (`goose configure` creates it).
/// - Claude Code and OpenCode: no reliable local check (credentials may live in the Keychain
///   or a helper), so Ready.
pub fn sign_in_state_with(kind: AgentKind, probe: &SignInProbe) -> SignInState {
    match kind {
        AgentKind::GeminiCli => gemini_sign_in(probe),
        AgentKind::CodexCli => codex_sign_in(probe),
        AgentKind::Pi => pi_sign_in(probe),
        AgentKind::Goose => goose_sign_in(probe),
        AgentKind::ClaudeCode | AgentKind::OpenCode => SignInState::Ready,
    }
}

/// [`sign_in_state_with`] for this process's environment.
pub fn sign_in_state(kind: AgentKind) -> SignInState {
    sign_in_state_with(kind, &SignInProbe::from_environment())
}

static GEMINI_AUTH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""(?:selectedType|selectedAuthType)"\s*:\s*"[^"\s]+""#).expect("valid regex")
});
static GOOSE_PROVIDER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)^\s*GOOSE_PROVIDER\s*:\s*["']?[^\s"'#]+"#).expect("valid regex")
});
static CODEX_STORE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)^\s*cli_auth_credentials_store\s*=\s*"?(\w+)"?"#).expect("valid regex")
});

/// Reads a small settings file. `Err(())` means it exists but could not be inspected.
fn read_settings(path: &Path) -> Result<Option<String>, ()> {
    let Ok(meta) = std::fs::metadata(path) else {
        return Ok(None);
    };
    if !meta.is_file() || meta.len() > SETTINGS_MAX_BYTES {
        return Err(());
    }
    std::fs::read_to_string(path).map(Some).map_err(|_| ())
}

fn gemini_sign_in(probe: &SignInProbe) -> SignInState {
    let env_auth = [
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "GOOGLE_GENAI_USE_VERTEXAI",
        "GOOGLE_GENAI_USE_GCA",
    ];
    if env_auth.iter().any(|k| probe.has_env(k)) {
        return SignInState::Ready;
    }
    let mut unreadable = false;
    let mut files: Vec<PathBuf> = Vec::new();
    if let Some(home) = &probe.home {
        files.push(home.join(".gemini").join("settings.json"));
    }
    files.extend(probe.gemini_system_settings.iter().cloned());
    for file in &files {
        match read_settings(file) {
            // Only the presence of a non-empty auth type is checked; nothing else is kept.
            Ok(Some(text)) if GEMINI_AUTH_RE.is_match(&text) => return SignInState::Ready,
            Ok(_) => {}
            Err(()) => unreadable = true,
        }
    }
    let env_file = probe.home.as_ref().is_some_and(|home| {
        home.join(".gemini").join(".env").exists() || home.join(".env").exists()
    });
    if unreadable || env_file {
        SignInState::Unknown
    } else {
        SignInState::NotSignedIn
    }
}

fn pi_sign_in(probe: &SignInProbe) -> SignInState {
    if ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "GEMINI_API_KEY"]
        .iter()
        .any(|k| probe.has_env(k))
    {
        return SignInState::Ready;
    }
    match &probe.home {
        // Existence only: `auth.json` holds tokens and is never opened.
        Some(home) if home.join(".pi").join("agent").join("auth.json").is_file() => {
            SignInState::Ready
        }
        _ => SignInState::Unknown,
    }
}

fn goose_sign_in(probe: &SignInProbe) -> SignInState {
    if probe.has_env("GOOSE_PROVIDER") {
        return SignInState::Ready;
    }
    let Some(config_dir) = probe
        .xdg_config_home
        .clone()
        .or_else(|| probe.home.as_ref().map(|h| h.join(".config")))
    else {
        return SignInState::Unknown;
    };
    // Only the provider key is matched; secrets live in the keychain or `secrets.yaml`,
    // which is never read.
    match read_settings(&config_dir.join("goose").join("config.yaml")) {
        Ok(Some(text)) if GOOSE_PROVIDER_RE.is_match(&text) => SignInState::Ready,
        Ok(_) => SignInState::NotSignedIn,
        Err(()) => SignInState::Unknown,
    }
}

fn codex_sign_in(probe: &SignInProbe) -> SignInState {
    if probe.has_env("OPENAI_API_KEY") {
        return SignInState::Ready;
    }
    let Some(dir) = probe
        .codex_home
        .clone()
        .or_else(|| probe.home.as_ref().map(|h| h.join(".codex")))
    else {
        return SignInState::Unknown;
    };
    // Existence only: `auth.json` holds tokens and is never opened.
    if dir.join("auth.json").is_file() {
        return SignInState::Ready;
    }
    match read_settings(&dir.join("config.toml")) {
        Ok(Some(text)) => match CODEX_STORE_RE
            .captures(&text)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
        {
            Some("file") | None => SignInState::NotSignedIn,
            Some(_) => SignInState::Unknown,
        },
        Ok(None) => SignInState::NotSignedIn,
        Err(()) => SignInState::Unknown,
    }
}

/// Directories searched for agent binaries, in priority order and without duplicates:
/// every absolute `PATH` entry, then `/opt/homebrew/bin`, `/usr/local/bin`, `~/.local/bin`,
/// `~/.bun/bin`, `~/.npm-global/bin`, `~/.cargo/bin`, and `~/.volta/bin`.
pub fn agent_search_dirs() -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path));
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin"));
    candidates.push(PathBuf::from("/usr/local/bin"));
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for rel in [
            ".local/bin",
            ".bun/bin",
            ".npm-global/bin",
            ".cargo/bin",
            ".volta/bin",
        ] {
            candidates.push(home.join(rel));
        }
    }
    dedupe_absolute(candidates)
}

pub(crate) fn dedupe_absolute(candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::with_capacity(candidates.len());
    for dir in candidates {
        // Relative entries such as `.` would make detection depend on the working directory.
        if dir.as_os_str().is_empty() || !dir.is_absolute() {
            continue;
        }
        if !out.contains(&dir) {
            out.push(dir);
        }
    }
    out
}

/// Synchronously locates every supported agent in `dirs` (no version probing).
/// Returns one entry per [`AgentKind::ALL`], in that order.
pub fn detect_agents_in(dirs: &[PathBuf]) -> Vec<DetectedAgent> {
    AgentKind::ALL
        .iter()
        .map(|&kind| DetectedAgent {
            kind,
            path: dirs
                .iter()
                .map(|d| d.join(kind.binary_name()))
                .find(|candidate| is_executable_file(candidate)),
            version: None,
            sign_in: SignInState::Ready,
        })
        .collect()
}

/// Locates every supported agent in [`agent_search_dirs`], probes `--version` concurrently, and
/// checks local sign-in signals for the installed ones.
pub async fn detect_agents() -> Vec<DetectedAgent> {
    let probe = SignInProbe::from_environment();
    let found: Vec<DetectedAgent> = detect_agents_in(&agent_search_dirs())
        .into_iter()
        .map(|a| {
            let sign_in = if a.is_available() {
                sign_in_state_with(a.kind, &probe)
            } else {
                SignInState::Ready
            };
            DetectedAgent { sign_in, ..a }
        })
        .collect();
    let mut handles = Vec::with_capacity(found.len());
    for agent in found {
        handles.push(tokio::spawn(async move {
            let version = match &agent.path {
                Some(path) => probe_version(path).await,
                None => None,
            };
            DetectedAgent { version, ..agent }
        }));
    }
    let mut out = Vec::with_capacity(handles.len());
    for (handle, kind) in handles.into_iter().zip(AgentKind::ALL) {
        out.push(handle.await.unwrap_or(DetectedAgent {
            kind,
            path: None,
            version: None,
            sign_in: SignInState::Ready,
        }));
    }
    out
}

/// Runs `<binary> --version` with a 5 s timeout and returns the first non-empty line.
pub(crate) async fn probe_version(binary: &Path) -> Option<String> {
    let cwd = std::env::temp_dir();
    let mut cmd = sanitised_command(binary, &cwd);
    cmd.arg("--version").stdin(std::process::Stdio::null());
    let output = tokio::time::timeout(VERSION_TIMEOUT, cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = if output.stdout.is_empty() {
        String::from_utf8_lossy(&output.stderr).into_owned()
    } else {
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let text = crate::run::strip_ansi(&text);
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(120).collect())
}

/// True for a regular file (or a symlink resolving to one) with any execute bit set.
pub(crate) fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedupe_keeps_order_and_drops_relative_entries() {
        let dirs = dedupe_absolute(vec![
            PathBuf::from("/a"),
            PathBuf::from("."),
            PathBuf::from(""),
            PathBuf::from("/b"),
            PathBuf::from("/a"),
            PathBuf::from("rel/bin"),
        ]);
        assert_eq!(dirs, vec![PathBuf::from("/a"), PathBuf::from("/b")]);
    }

    fn probe(home: &Path) -> SignInProbe {
        SignInProbe {
            home: Some(home.to_path_buf()),
            codex_home: None,
            xdg_config_home: None,
            gemini_system_settings: Vec::new(),
            env_present: Vec::new(),
        }
    }

    #[test]
    fn gemini_needs_a_selected_auth_type() {
        let home = tempfile::tempdir().unwrap();
        let p = probe(home.path());
        assert_eq!(
            sign_in_state_with(AgentKind::GeminiCli, &p),
            SignInState::NotSignedIn
        );

        let dir = home.path().join(".gemini");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), r#"{"theme": "Default"}"#).unwrap();
        assert_eq!(
            sign_in_state_with(AgentKind::GeminiCli, &p),
            SignInState::NotSignedIn
        );

        std::fs::write(
            dir.join("settings.json"),
            "{\n  // comments are allowed\n  \"security\": {\"auth\": {\"selectedType\": \"oauth-personal\"}}\n}",
        )
        .unwrap();
        assert_eq!(
            sign_in_state_with(AgentKind::GeminiCli, &p),
            SignInState::Ready
        );

        std::fs::write(
            dir.join("settings.json"),
            r#"{"selectedAuthType": "gemini-api-key"}"#,
        )
        .unwrap();
        assert_eq!(
            sign_in_state_with(AgentKind::GeminiCli, &p),
            SignInState::Ready
        );
    }

    #[test]
    fn gemini_env_and_dotenv_signals() {
        let home = tempfile::tempdir().unwrap();
        let mut p = probe(home.path());
        p.env_present = vec!["GEMINI_API_KEY".to_string()];
        assert_eq!(
            sign_in_state_with(AgentKind::GeminiCli, &p),
            SignInState::Ready
        );

        let p = probe(home.path());
        std::fs::create_dir_all(home.path().join(".gemini")).unwrap();
        std::fs::write(home.path().join(".gemini").join(".env"), "X=1").unwrap();
        assert_eq!(
            sign_in_state_with(AgentKind::GeminiCli, &p),
            SignInState::Unknown,
            "a .env file may hold a key and is never read"
        );
    }

    #[test]
    fn gemini_system_settings_count() {
        let home = tempfile::tempdir().unwrap();
        let system = tempfile::tempdir().unwrap();
        let file = system.path().join("settings.json");
        std::fs::write(
            &file,
            r#"{"security":{"auth":{"selectedType":"vertex-ai"}}}"#,
        )
        .unwrap();
        let mut p = probe(home.path());
        p.gemini_system_settings = vec![file];
        assert_eq!(
            sign_in_state_with(AgentKind::GeminiCli, &p),
            SignInState::Ready
        );
    }

    #[test]
    fn codex_checks_auth_file_existence_and_keyring_config() {
        let home = tempfile::tempdir().unwrap();
        let p = probe(home.path());
        assert_eq!(
            sign_in_state_with(AgentKind::CodexCli, &p),
            SignInState::NotSignedIn
        );

        let dir = home.path().join(".codex");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), "model = \"o4\"\n").unwrap();
        assert_eq!(
            sign_in_state_with(AgentKind::CodexCli, &p),
            SignInState::NotSignedIn
        );

        std::fs::write(
            dir.join("config.toml"),
            "cli_auth_credentials_store = \"keyring\"\n",
        )
        .unwrap();
        assert_eq!(
            sign_in_state_with(AgentKind::CodexCli, &p),
            SignInState::Unknown
        );

        std::fs::write(dir.join("auth.json"), "{}").unwrap();
        assert_eq!(
            sign_in_state_with(AgentKind::CodexCli, &p),
            SignInState::Ready
        );
    }

    #[test]
    fn codex_home_and_api_key_env_are_honoured() {
        let home = tempfile::tempdir().unwrap();
        let custom = tempfile::tempdir().unwrap();
        std::fs::write(custom.path().join("auth.json"), "{}").unwrap();
        let mut p = probe(home.path());
        p.codex_home = Some(custom.path().to_path_buf());
        assert_eq!(
            sign_in_state_with(AgentKind::CodexCli, &p),
            SignInState::Ready
        );

        let mut p = probe(home.path());
        p.env_present = vec!["OPENAI_API_KEY".to_string()];
        assert_eq!(
            sign_in_state_with(AgentKind::CodexCli, &p),
            SignInState::Ready
        );
    }

    #[test]
    fn pi_is_ready_with_an_auth_file_or_a_provider_key() {
        let home = tempfile::tempdir().unwrap();
        let mut p = probe(home.path());
        assert_eq!(sign_in_state_with(AgentKind::Pi, &p), SignInState::Unknown);
        p.env_present = vec!["ANTHROPIC_API_KEY".to_string()];
        assert_eq!(sign_in_state_with(AgentKind::Pi, &p), SignInState::Ready);
        p.env_present.clear();
        let dir = home.path().join(".pi").join("agent");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("auth.json"), "{}").unwrap();
        assert_eq!(sign_in_state_with(AgentKind::Pi, &p), SignInState::Ready);
    }

    #[test]
    fn goose_needs_a_configured_provider() {
        let home = tempfile::tempdir().unwrap();
        let mut p = probe(home.path());
        assert_eq!(
            sign_in_state_with(AgentKind::Goose, &p),
            SignInState::NotSignedIn
        );
        let dir = home.path().join(".config").join("goose");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.yaml"), "GOOSE_MODEL: x\n").unwrap();
        assert_eq!(
            sign_in_state_with(AgentKind::Goose, &p),
            SignInState::NotSignedIn
        );
        std::fs::write(dir.join("config.yaml"), "GOOSE_PROVIDER: anthropic\n").unwrap();
        assert_eq!(sign_in_state_with(AgentKind::Goose, &p), SignInState::Ready);

        let xdg = tempfile::tempdir().unwrap();
        p.xdg_config_home = Some(xdg.path().to_path_buf());
        assert_eq!(
            sign_in_state_with(AgentKind::Goose, &p),
            SignInState::NotSignedIn
        );
        p.env_present = vec!["GOOSE_PROVIDER".to_string()];
        assert_eq!(sign_in_state_with(AgentKind::Goose, &p), SignInState::Ready);
    }

    #[test]
    fn agents_without_a_reliable_check_stay_ready() {
        let home = tempfile::tempdir().unwrap();
        let p = probe(home.path());
        for kind in [AgentKind::ClaudeCode, AgentKind::OpenCode] {
            assert_eq!(sign_in_state_with(kind, &p), SignInState::Ready);
        }
    }

    #[test]
    fn readiness_combines_install_and_sign_in() {
        let mut a = DetectedAgent {
            kind: AgentKind::GeminiCli,
            path: None,
            version: None,
            sign_in: SignInState::NotSignedIn,
        };
        assert_eq!(a.readiness(), AgentReadiness::NotInstalled);
        assert!(!a.is_ready());
        a.path = Some(PathBuf::from("/opt/homebrew/bin/gemini"));
        assert_eq!(a.readiness(), AgentReadiness::NotSignedIn);
        assert!(!a.is_ready());
        assert_eq!(
            a.remediation().unwrap(),
            "Run `gemini` once in Terminal to choose a sign-in method, then Re-scan."
        );
        a.sign_in = SignInState::Unknown;
        assert!(a.is_ready());
        a.sign_in = SignInState::Ready;
        assert!(a.is_ready());
        assert!(a.remediation().is_none());
    }

    #[test]
    fn search_dirs_include_homebrew_and_user_locations() {
        let dirs = agent_search_dirs();
        assert!(dirs.contains(&PathBuf::from("/opt/homebrew/bin")));
        assert!(dirs.contains(&PathBuf::from("/usr/local/bin")));
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            assert!(dirs.contains(&home.join(".bun/bin")));
            assert!(dirs.contains(&home.join(".volta/bin")));
        }
        let mut sorted = dirs.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), dirs.len(), "no duplicates");
    }
}
