//! Sandboxed, non-interactive execution of agent CLIs.
//!
//! Every agent runs with an explicit argument array (never a shell), in an empty sandbox
//! directory, with a cleared environment plus an allowlist, a timeout, and capped output.
//! Prompts and environment values are never logged.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use ds_domain::AgentKind;
use regex::Regex;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::watch;

use crate::detect::{DetectedAgent, agent_search_dirs, dedupe_absolute};
use crate::error::AgentError;
use crate::plan::{AgentPlan, AgentSummary, parse_agent_reply, parse_summary_reply};
use crate::skills::SkillBundle;

/// Default per-request timeout, matching `AiSettings::default().timeout_secs`.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(180);
/// Maximum stdout (or output file) bytes kept from an agent.
pub const STDOUT_CAP_BYTES: usize = 2 * 1024 * 1024;
/// Maximum trailing stderr bytes kept for error messages.
pub const STDERR_TAIL_BYTES: usize = 4 * 1024;
/// Name of the sandbox folder inside the app support directory.
pub const SANDBOX_DIR_NAME: &str = "agent-sandbox";
/// Bundle identifier used for the app support directory; must match
/// `ds_local_storage::DEFAULT_BUNDLE_ID` (asserted in tests).
pub const APP_BUNDLE_ID: &str = "dev.databasestudio.app";

const CODEX_OUTPUT_FILE: &str = "codex-last-message.txt";
const GEMINI_INSTRUCTION: &str =
    "Follow the instructions in the input exactly and reply with the JSON object only.";
/// Pi prepends piped stdin to its first message, so the prompt travels on stdin and this
/// short instruction is the message.
const PI_INSTRUCTION: &str = GEMINI_INSTRUCTION;

/// Codex CLI features that expose tools or load outside context. Each is switched off with
/// `-c features.<name>=false`, which Codex accepts (and ignores) for names a given version does
/// not know, unlike `--disable`, which fails on an unknown name. Turning off the code-mode host
/// makes the remaining `exec` wrapper fail closed.
const CODEX_DISABLED_FEATURES: &[&str] = &[
    "shell_tool",
    "unified_exec",
    "code_mode_host",
    "apps",
    "plugins",
    "hooks",
    "browser_use",
    "computer_use",
    "image_generation",
    "view_image",
    "goals",
    "sleep_tool",
    "tool_suggest",
    "multi_agent",
    "multi_agent_v2",
];

/// Name of the OpenCode agent defined by [`OPENCODE_CONFIG`].
pub const OPENCODE_AGENT: &str = "database-studio";
/// Inline OpenCode configuration (`OPENCODE_CONFIG_CONTENT`): a primary agent whose rules deny
/// every action. OpenCode appends these after its defaults and the last matching rule wins, so
/// tools are hidden from the model and every call is refused.
const OPENCODE_CONFIG: &str = r#"{"agents":{"database-studio":{"mode":"primary","description":"Database Studio SQL planner with no tools","permissions":[{"action":"*","resource":"*","effect":"deny"},{"action":"skill","resource":"*","effect":"deny"}]}}}"#;

/// File name of the Gemini CLI deny-all policy written into the sandbox before each launch.
pub const GEMINI_POLICY_FILE: &str = "database-studio-deny-all.toml";
/// Gemini CLI policy loaded at the admin tier, so no user, workspace, or extension rule can
/// re-allow a tool. Plan mode alone still allows read-only tools such as web fetch.
pub const GEMINI_DENY_ALL_POLICY: &str = "# Written by Database Studio before each agent run.\n\
# Agents plan SQL from the schema and the question only, so every tool is denied.\n\
[[rule]]\n\
toolName = \"*\"\n\
decision = \"deny\"\n\
priority = 999\n";

/// Environment variables passed through to agents when present. Everything else is cleared.
const ENV_ALLOWLIST: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "CODEX_HOME",
    "XDG_CONFIG_HOME",
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_CLOUD_PROJECT",
    "GOOGLE_GENAI_USE_VERTEXAI",
    "GOOGLE_GENAI_USE_GCA",
    "GOOSE_PROVIDER",
    "GOOSE_MODEL",
];

const SYSTEM_PATH_DIRS: &[&str] = &["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// A fully specified agent process launch. `Debug` never prints the prompt.
#[derive(Clone, PartialEq, Eq)]
pub struct AgentInvocation {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Text written to the agent's stdin, then closed. `None` connects stdin to null.
    pub stdin: Option<String>,
    /// File the agent writes its final reply to (preferred over stdout when present).
    pub output_file: Option<PathBuf>,
    /// Fixed, non-secret variables set for this agent on top of the allowlist.
    pub env: Vec<(&'static str, &'static str)>,
    /// Fixed, non-secret files written inside the sandbox before launch (for example the
    /// Gemini CLI deny-all policy). Paths outside the sandbox are refused.
    pub support_files: Vec<(PathBuf, &'static str)>,
}

impl fmt::Debug for AgentInvocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentInvocation")
            .field("program", &self.program)
            .field("arg_count", &self.args.len())
            .field("stdin_bytes", &self.stdin.as_ref().map(String::len))
            .field("output_file", &self.output_file)
            .field(
                "env_keys",
                &self.env.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
            )
            .field(
                "support_files",
                &self
                    .support_files
                    .iter()
                    .map(|(p, _)| p)
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

/// Stops an in-flight agent run. Clones share one signal, so the UI can keep a clone while the
/// run owns another. Cancelling kills the agent's process group and the run returns
/// [`AgentError::Cancelled`]; nothing the agent produced is used.
#[derive(Clone)]
pub struct AgentCancel {
    tx: Arc<watch::Sender<bool>>,
}

impl Default for AgentCancel {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for AgentCancel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentCancel")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl AgentCancel {
    pub fn new() -> Self {
        let (tx, _rx) = watch::channel(false);
        Self { tx: Arc::new(tx) }
    }

    /// Requests cancellation. Idempotent; later runs with this handle stop immediately.
    pub fn cancel(&self) {
        self.tx.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.tx.borrow()
    }

    /// True when both handles control the same run.
    pub fn same_as(&self, other: &AgentCancel) -> bool {
        Arc::ptr_eq(&self.tx, &other.tx)
    }

    /// Resolves once [`AgentCancel::cancel`] has been called.
    pub async fn cancelled(&self) {
        let mut rx = self.tx.subscribe();
        // The sender lives as long as `self`, so this only returns once cancelled.
        let _ = rx.wait_for(|cancelled| *cancelled).await;
    }
}

async fn wait_cancelled(cancel: Option<&AgentCancel>) {
    match cancel {
        Some(c) => c.cancelled().await,
        None => std::future::pending().await,
    }
}

/// Builds the verified non-interactive invocation for `kind`.
///
/// The prompt travels on stdin for every agent except OpenCode, whose CLI only accepts the
/// message as an argument (acceptable because prompts carry schema and the question only).
///
/// Every launch gives the agent no tools and keeps the user's own instructions, skills,
/// plugins, and MCP servers out of the run, so the agent sees only the app's prompt:
///
/// - Claude Code runs with `--tools ""`, `--strict-mcp-config` (no MCP servers), and
///   `CLAUDE_CODE_SAFE_MODE=1`, which skips `CLAUDE.md` memory, skills, plugins, and hooks while
///   keeping the user's sign-in (the variable is ignored by versions without safe mode).
/// - Codex CLI runs `exec` with a read-only sandbox, ignores the user's `config.toml` (and the
///   MCP servers it declares) and execution-policy rules, switches off the tool features in
///   [`CODEX_DISABLED_FEATURES`] and web search, and leaves out `AGENTS.md` project docs and the
///   skills list.
/// - OpenCode runs with a private server (`--standalone`, not the shared background service)
///   and the [`OPENCODE_AGENT`] agent from [`OPENCODE_CONFIG`], which denies every action. Project
///   configuration and Claude Code compatibility files are not loaded.
/// - Gemini CLI runs in plan mode, trusts only the empty sandbox for this run (`--skip-trust`,
///   without which an untrusted folder silently drops plan mode), loads no extensions, and
///   loads [`GEMINI_DENY_ALL_POLICY`] at the admin tier.
/// - Pi runs in print mode with no tools, extensions, skills, MCP servers, context files, or
///   saved session.
/// - Goose runs one recipe-free `run` that reads the prompt from stdin, keeps no session, and
///   prints only the model's reply. `GOOSE_MODE=approve` makes any tool call wait for an
///   approval that never comes (stdin is closed), so nothing runs without the user.
pub fn invocation_for(
    kind: AgentKind,
    binary: &Path,
    prompt: &str,
    sandbox: &Path,
) -> AgentInvocation {
    let program = binary.to_path_buf();
    let owned = |items: &[&str]| items.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    match kind {
        AgentKind::ClaudeCode => AgentInvocation {
            program,
            // `--tools ""` (an empty argument) disables every tool.
            args: owned(&[
                "-p",
                "--output-format",
                "text",
                "--no-session-persistence",
                "--tools",
                "",
                "--strict-mcp-config",
            ]),
            stdin: Some(prompt.to_string()),
            output_file: None,
            env: vec![("CLAUDE_CODE_SAFE_MODE", "1")],
            support_files: Vec::new(),
        },
        AgentKind::CodexCli => {
            let output_file = sandbox.join(CODEX_OUTPUT_FILE);
            let mut args = owned(&[
                "exec",
                "--skip-git-repo-check",
                "--ephemeral",
                "--ignore-user-config",
                "--ignore-rules",
                "-s",
                "read-only",
            ]);
            for feature in CODEX_DISABLED_FEATURES {
                args.push("-c".to_string());
                args.push(format!("features.{feature}=false"));
            }
            args.extend(owned(&[
                "-c",
                "web_search=\"disabled\"",
                "-c",
                "project_doc_max_bytes=0",
                "-c",
                "skills.include_instructions=false",
                "-o",
            ]));
            args.push(output_file.to_string_lossy().into_owned());
            args.push("-".to_string());
            AgentInvocation {
                program,
                args,
                stdin: Some(prompt.to_string()),
                output_file: Some(output_file),
                env: Vec::new(),
                support_files: Vec::new(),
            }
        }
        AgentKind::OpenCode => AgentInvocation {
            program,
            args: vec![
                "run".to_string(),
                "--standalone".to_string(),
                "--archived".to_string(),
                "--agent".to_string(),
                OPENCODE_AGENT.to_string(),
                prompt.to_string(),
            ],
            stdin: None,
            output_file: None,
            env: vec![
                ("OPENCODE_CONFIG_CONTENT", OPENCODE_CONFIG),
                ("OPENCODE_DISABLE_PROJECT_CONFIG", "1"),
                ("OPENCODE_DISABLE_CLAUDE_CODE", "1"),
                ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
            ],
            support_files: Vec::new(),
        },
        AgentKind::GeminiCli => {
            let policy = sandbox.join(GEMINI_POLICY_FILE);
            let mut args = owned(&["--skip-trust", "--approval-mode", "plan", "--admin-policy"]);
            args.push(policy.to_string_lossy().into_owned());
            args.extend(owned(&[
                "-e",
                "none",
                "-o",
                "text",
                "-p",
                GEMINI_INSTRUCTION,
            ]));
            AgentInvocation {
                program,
                args,
                stdin: Some(prompt.to_string()),
                output_file: None,
                env: Vec::new(),
                support_files: vec![(policy, GEMINI_DENY_ALL_POLICY)],
            }
        }
        AgentKind::Pi => AgentInvocation {
            program,
            args: owned(&[
                "-p",
                "--mode",
                "text",
                "--no-session",
                "--no-tools",
                "--no-extensions",
                "--no-skills",
                "--no-prompt-templates",
                "--no-context-files",
                "--no-mcp",
                "--no-approve",
                "--offline",
                "--",
                PI_INSTRUCTION,
            ]),
            stdin: Some(prompt.to_string()),
            output_file: None,
            env: Vec::new(),
            support_files: Vec::new(),
        },
        AgentKind::Goose => AgentInvocation {
            program,
            args: owned(&[
                "run",
                "--no-session",
                "--quiet",
                "--output-format",
                "text",
                "--instructions",
                "-",
            ]),
            stdin: Some(prompt.to_string()),
            output_file: None,
            env: vec![
                ("GOOSE_MODE", "approve"),
                ("GOOSE_DISABLE_SESSION_NAMING", "true"),
            ],
            support_files: Vec::new(),
        },
    }
}

/// [`invocation_for`] with the model chosen in Settings, passed with the agent's own model
/// flag (`--model`, or `-m` for Codex CLI) right after its subcommand. Names that fail
/// [`ds_domain::normalise_model_name`] are ignored, so the agent falls back to its default.
pub fn invocation_with_model(
    kind: AgentKind,
    binary: &Path,
    prompt: &str,
    sandbox: &Path,
    model: Option<&str>,
) -> AgentInvocation {
    let mut invocation = invocation_for(kind, binary, prompt, sandbox);
    let Some(model) = model.and_then(|m| ds_domain::normalise_model_name(m).ok().flatten()) else {
        return invocation;
    };
    let (at, flag) = match kind {
        AgentKind::ClaudeCode | AgentKind::GeminiCli | AgentKind::Pi => (0, "--model"),
        AgentKind::CodexCli => (1, "-m"),
        AgentKind::OpenCode | AgentKind::Goose => (1, "--model"),
    };
    invocation.args.splice(at..at, [flag.to_string(), model]);
    invocation
}

/// How a harness receives the built-in skills (see `crate::skills`).
///
/// Native skill loading needs a tool in every supported harness, and agents run with none, so
/// the app injects the rendered skills itself through the strongest verified channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillChannel {
    /// `--append-system-prompt <text>`, added to the harness's own system prompt
    /// (Claude Code).
    AppendSystemPrompt,
    /// `-c developer_instructions="<text>"`, Codex CLI's developer instructions setting.
    DeveloperInstructions,
    /// Placed before the request in the prompt itself (OpenCode, Gemini CLI, Pi, Goose), whose
    /// system channels would replace the harness prompt, need a config file, or are not delivered
    /// to the model (Pi 1.5.0 leaves `system.content` empty).
    PromptPreamble,
}

/// The skill channel used for `kind`.
pub fn skill_channel(kind: AgentKind) -> SkillChannel {
    match kind {
        AgentKind::ClaudeCode => SkillChannel::AppendSystemPrompt,
        AgentKind::CodexCli => SkillChannel::DeveloperInstructions,
        AgentKind::OpenCode | AgentKind::GeminiCli | AgentKind::Pi | AgentKind::Goose => {
            SkillChannel::PromptPreamble
        }
    }
}

/// Codex `-c` values are parsed as TOML. A JSON string literal is a valid TOML basic string
/// (both escape quotes, backslashes, and control characters the same way), so the text arrives
/// unchanged and can never be read as another key.
fn toml_basic_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string())
}

/// [`invocation_with_model`] plus the built-in `skills`, injected through
/// [`skill_channel`]. An empty bundle gives exactly the [`invocation_with_model`] launch, and
/// every safety flag of [`invocation_for`] is kept unchanged.
pub fn invocation_with_skills(
    kind: AgentKind,
    binary: &Path,
    prompt: &str,
    sandbox: &Path,
    model: Option<&str>,
    skills: &SkillBundle,
) -> AgentInvocation {
    if skills.is_empty() {
        return invocation_with_model(kind, binary, prompt, sandbox, model);
    }
    match skill_channel(kind) {
        SkillChannel::PromptPreamble => {
            let combined = format!("{}\n\n{prompt}", skills.text());
            invocation_with_model(kind, binary, &combined, sandbox, model)
        }
        SkillChannel::AppendSystemPrompt => {
            let mut invocation = invocation_with_model(kind, binary, prompt, sandbox, model);
            // Insert before any trailing `--` separator so options stay parsed as flags.
            let at = invocation
                .args
                .iter()
                .position(|a| a == "--")
                .unwrap_or(invocation.args.len());
            invocation.args.splice(
                at..at,
                [
                    "--append-system-prompt".to_string(),
                    skills.text().to_string(),
                ],
            );
            invocation
        }
        SkillChannel::DeveloperInstructions => {
            let mut invocation = invocation_with_model(kind, binary, prompt, sandbox, model);
            // Before the trailing `-` that makes Codex read the prompt from stdin.
            let at = invocation.args.len().saturating_sub(1);
            invocation.args.splice(
                at..at,
                [
                    "-c".to_string(),
                    format!(
                        "developer_instructions={}",
                        toml_basic_string(skills.text())
                    ),
                ],
            );
            invocation
        }
    }
}

/// `~/Library/Application Support/dev.databasestudio.app/agent-sandbox` on macOS, following the
/// app support convention of `ds_local_storage::default_state_path`.
pub fn default_sandbox_dir() -> PathBuf {
    default_sandbox_dir_for(APP_BUNDLE_ID)
}

/// Sandbox directory for a specific bundle identifier.
pub fn default_sandbox_dir_for(bundle_id: &str) -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_absolute());
    match home {
        #[cfg(target_os = "macos")]
        Some(home) => home
            .join("Library")
            .join("Application Support")
            .join(bundle_id)
            .join(SANDBOX_DIR_NAME),
        #[cfg(not(target_os = "macos"))]
        Some(home) => home
            .join(".local")
            .join("share")
            .join(bundle_id)
            .join(SANDBOX_DIR_NAME),
        None => std::env::temp_dir().join(bundle_id).join(SANDBOX_DIR_NAME),
    }
}

/// Creates the sandbox directory with owner-only permissions.
fn prepare_sandbox(sandbox: &Path) -> Result<(), AgentError> {
    std::fs::create_dir_all(sandbox)
        .map_err(|e| AgentError::Io(format!("could not create the agent sandbox folder: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(sandbox, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Writes each fixed support file directly inside `sandbox` with owner-only permissions.
///
/// Any existing entry (including a symbolic link) is removed first and the file is created
/// fresh, so the content is always exactly the app's own text. Paths that are not a direct
/// child of the sandbox are refused.
fn write_support_files(
    files: &[(PathBuf, &'static str)],
    sandbox: &Path,
) -> Result<(), AgentError> {
    use std::io::Write;
    for (path, contents) in files {
        if path.parent() != Some(sandbox) || path.file_name().is_none() {
            return Err(AgentError::Io(
                "an agent support file must be inside the sandbox folder".to_string(),
            ));
        }
        let _ = std::fs::remove_file(path);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(path)
            .map_err(|e| AgentError::Io(format!("could not write an agent support file: {e}")))?;
        file.write_all(contents.as_bytes())
            .map_err(|e| AgentError::Io(format!("could not write an agent support file: {e}")))?;
    }
    Ok(())
}

/// `PATH` for agent processes: the agent's own folder, the detection search folders, and the
/// system folders, so Node- or Bun-based CLIs can find their interpreter from a GUI launch.
fn agent_path_env(program: &Path) -> Option<OsString> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(parent) = program.parent() {
        dirs.push(parent.to_path_buf());
    }
    dirs.extend(agent_search_dirs());
    dirs.extend(SYSTEM_PATH_DIRS.iter().map(PathBuf::from));
    std::env::join_paths(dedupe_absolute(dirs)).ok()
}

/// A command with a cleared environment, the allowlisted variables, and no colour output.
pub(crate) fn sanitised_command(program: &Path, cwd: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.current_dir(cwd).env_clear().kill_on_drop(true);
    for key in ENV_ALLOWLIST {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    if let Some(path) = agent_path_env(program) {
        cmd.env("PATH", path);
    }
    cmd.env("NO_COLOR", "1").env("TERM", "dumb");
    cmd
}

static ANSI_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-Z\\-_]")
        .expect("valid ANSI regex")
});

/// Removes ANSI escape sequences (colours, cursor movement, OSC titles).
pub fn strip_ansi(text: &str) -> String {
    ANSI_RE.replace_all(text, "").into_owned()
}

async fn read_capped<R: AsyncRead + Unpin>(reader: Option<R>, cap: usize) -> (Vec<u8>, bool) {
    let Some(mut reader) = reader else {
        return (Vec::new(), false);
    };
    let mut out = Vec::new();
    let mut truncated = false;
    let mut buf = [0u8; 8192];
    loop {
        match reader.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let room = cap.saturating_sub(out.len());
                if n > room {
                    truncated = true;
                }
                // Keep draining past the cap so the agent never blocks on a full pipe.
                out.extend_from_slice(&buf[..n.min(room)]);
            }
        }
    }
    (out, truncated)
}

async fn read_tail<R: AsyncRead + Unpin>(reader: Option<R>, cap: usize) -> Vec<u8> {
    let Some(mut reader) = reader else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() > cap * 2 {
                    out.drain(..out.len() - cap);
                }
            }
        }
    }
    if out.len() > cap {
        out.drain(..out.len() - cap);
    }
    out
}

fn tail_text(bytes: &[u8]) -> String {
    let start = bytes.len().saturating_sub(STDERR_TAIL_BYTES);
    strip_ansi(&String::from_utf8_lossy(&bytes[start..]))
        .trim()
        .to_string()
}

/// Runs an agent process to completion and returns its reply text (ANSI stripped, trimmed).
///
/// The reply is read from `output_file` when the agent wrote one, otherwise from stdout.
pub async fn run_agent(
    invocation: &AgentInvocation,
    sandbox: &Path,
    timeout: Duration,
) -> Result<String, AgentError> {
    run_agent_cancellable(invocation, sandbox, timeout, None).await
}

/// Like [`run_agent`], but stops early when `cancel` fires: the agent's whole process group is
/// killed and [`AgentError::Cancelled`] is returned.
pub async fn run_agent_cancellable(
    invocation: &AgentInvocation,
    sandbox: &Path,
    timeout: Duration,
    cancel: Option<&AgentCancel>,
) -> Result<String, AgentError> {
    if cancel.is_some_and(AgentCancel::is_cancelled) {
        return Err(AgentError::Cancelled);
    }
    prepare_sandbox(sandbox)?;
    write_support_files(&invocation.support_files, sandbox)?;
    if let Some(file) = &invocation.output_file {
        // Never mistake a previous run's reply for this one.
        let _ = std::fs::remove_file(file);
    }

    let program_name = invocation
        .program
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut cmd = sanitised_command(&invocation.program, sandbox);
    cmd.envs(invocation.env.iter().copied())
        .args(&invocation.args)
        .stdin(if invocation.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Its own process group, so stopping the agent also stops anything it started.
    #[cfg(unix)]
    cmd.process_group(0);

    let started = Instant::now();
    let mut child = cmd.spawn().map_err(|e| {
        AgentError::Io(format!(
            "could not start {}: {e}",
            invocation.program.display()
        ))
    })?;
    tracing::info!(agent = %program_name, "agent process started");
    let child_pid = child.id();

    let stdin_pipe = child.stdin.take();
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let input = invocation.stdin.as_deref();

    let io = async {
        let write = async move {
            if let (Some(mut pipe), Some(text)) = (stdin_pipe, input) {
                // A broken pipe just means the agent stopped reading; its exit status decides.
                let _ = pipe.write_all(text.as_bytes()).await;
                let _ = pipe.shutdown().await;
            }
        };
        let ((), (stdout, truncated), stderr, status) = tokio::join!(
            write,
            read_capped(stdout_pipe, STDOUT_CAP_BYTES),
            read_tail(stderr_pipe, STDERR_TAIL_BYTES),
            child.wait()
        );
        (stdout, truncated, stderr, status)
    };

    let outcome = tokio::select! {
        done = tokio::time::timeout(timeout, io) => Some(done),
        () = wait_cancelled(cancel) => None,
    };
    let (stdout, truncated, stderr, status) = match outcome {
        Some(Ok(done)) => done,
        Some(Err(_)) => {
            stop_process_tree(&mut child, child_pid).await;
            tracing::warn!(agent = %program_name, timeout_ms = timeout.as_millis() as u64, "agent timed out");
            return Err(AgentError::Timeout {
                secs: timeout.as_secs_f64().ceil() as u64,
            });
        }
        None => {
            stop_process_tree(&mut child, child_pid).await;
            if let Some(file) = &invocation.output_file {
                let _ = std::fs::remove_file(file);
            }
            tracing::info!(
                agent = %program_name,
                elapsed_ms = started.elapsed().as_millis() as u64,
                "agent run stopped by the user"
            );
            return Err(AgentError::Cancelled);
        }
    };
    let status =
        status.map_err(|e| AgentError::Io(format!("waiting for the agent failed: {e}")))?;

    tracing::info!(
        agent = %program_name,
        elapsed_ms = started.elapsed().as_millis() as u64,
        exit_code = ?status.code(),
        stdout_bytes = stdout.len(),
        stdout_truncated = truncated,
        "agent process finished"
    );

    if !status.success() {
        let mut tail = tail_text(&stderr);
        if tail.is_empty() {
            // Some CLIs report sign-in problems on stdout.
            tail = tail_text(&stdout);
        }
        if let Some(file) = &invocation.output_file {
            let _ = std::fs::remove_file(file);
        }
        return Err(AgentError::ExitFailure {
            code: status.code(),
            stderr_tail: tail,
        });
    }

    let mut reply = None;
    if let Some(file) = &invocation.output_file {
        if let Ok(bytes) = std::fs::read(file) {
            let bytes = &bytes[..bytes.len().min(STDOUT_CAP_BYTES)];
            let text = String::from_utf8_lossy(bytes).trim().to_string();
            if !text.is_empty() {
                reply = Some(text);
            }
        }
        let _ = std::fs::remove_file(file);
    }
    let reply = reply.unwrap_or_else(|| String::from_utf8_lossy(&stdout).into_owned());
    let reply = strip_ansi(&reply).trim().to_string();
    if reply.is_empty() {
        return Err(AgentError::InvalidReply {
            detail: "the agent produced no output".to_string(),
        });
    }
    Ok(reply)
}

/// Kills the agent and every process in its group, then reaps the agent (bounded wait).
async fn stop_process_tree(child: &mut tokio::process::Child, pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(pid) = pid {
        // `kill -KILL -- -<pgid>` with an explicit argument array (never a shell). The agent was
        // started with `process_group(0)`, so its group id equals its pid.
        let _ = std::process::Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(unix))]
    let _ = pid;
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
}

fn require_binary(agent: &DetectedAgent) -> Result<&Path, AgentError> {
    agent
        .path
        .as_deref()
        .ok_or(AgentError::NotInstalled(agent.kind))
}

/// Sends a plan (or fix) prompt to `agent` in the default sandbox and parses the plan.
pub async fn ask_agent(
    agent: &DetectedAgent,
    prompt: &str,
    timeout: Duration,
) -> Result<AgentPlan, AgentError> {
    ask_agent_in(agent, prompt, &default_sandbox_dir(), timeout).await
}

/// Like [`ask_agent`], with a caller-supplied sandbox directory.
pub async fn ask_agent_in(
    agent: &DetectedAgent,
    prompt: &str,
    sandbox: &Path,
    timeout: Duration,
) -> Result<AgentPlan, AgentError> {
    ask_agent_cancellable_in(
        agent,
        None,
        &SkillBundle::default(),
        prompt,
        sandbox,
        timeout,
        None,
    )
    .await
}

/// Like [`ask_agent`], but stops (killing the agent) when `cancel` fires. `model` is the
/// model chosen in Settings for this agent, if any, and `skills` the built-in skills chosen
/// for this request (for example [`SkillBundle::for_plan`]).
pub async fn ask_agent_cancellable(
    agent: &DetectedAgent,
    model: Option<&str>,
    skills: &SkillBundle,
    prompt: &str,
    timeout: Duration,
    cancel: &AgentCancel,
) -> Result<AgentPlan, AgentError> {
    ask_agent_cancellable_in(
        agent,
        model,
        skills,
        prompt,
        &default_sandbox_dir(),
        timeout,
        Some(cancel),
    )
    .await
}

/// Like [`ask_agent_in`], with a model, built-in skills, and an optional cancellation handle.
pub async fn ask_agent_cancellable_in(
    agent: &DetectedAgent,
    model: Option<&str>,
    skills: &SkillBundle,
    prompt: &str,
    sandbox: &Path,
    timeout: Duration,
    cancel: Option<&AgentCancel>,
) -> Result<AgentPlan, AgentError> {
    let binary = require_binary(agent)?;
    let invocation = invocation_with_skills(agent.kind, binary, prompt, sandbox, model, skills);
    let raw = run_agent_cancellable(&invocation, sandbox, timeout, cancel).await?;
    parse_agent_reply(&raw)
}

/// Sends a summary prompt (see `build_summary_prompt`) to `agent` and parses the answer.
/// `skills` is normally [`SkillBundle::for_summary`].
pub async fn summarise(
    agent: &DetectedAgent,
    model: Option<&str>,
    skills: &SkillBundle,
    prompt: &str,
    timeout: Duration,
) -> Result<AgentSummary, AgentError> {
    summarise_in(
        agent,
        model,
        skills,
        prompt,
        &default_sandbox_dir(),
        timeout,
    )
    .await
}

/// Like [`summarise`], with a caller-supplied sandbox directory.
pub async fn summarise_in(
    agent: &DetectedAgent,
    model: Option<&str>,
    skills: &SkillBundle,
    prompt: &str,
    sandbox: &Path,
    timeout: Duration,
) -> Result<AgentSummary, AgentError> {
    let binary = require_binary(agent)?;
    let invocation = invocation_with_skills(agent.kind, binary, prompt, sandbox, model, skills);
    let raw = run_agent(&invocation, sandbox, timeout).await?;
    parse_summary_reply(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_handles_share_one_signal() {
        let a = AgentCancel::new();
        let b = a.clone();
        assert!(a.same_as(&b));
        assert!(!a.same_as(&AgentCancel::new()));
        assert!(!b.is_cancelled());
        a.cancel();
        assert!(b.is_cancelled());
    }

    #[test]
    fn strips_colour_and_osc_sequences() {
        let raw = "\x1b[1;32m{\"ok\":1}\x1b[0m\x1b]0;title\x07 done";
        assert_eq!(strip_ansi(raw), "{\"ok\":1} done");
    }

    #[test]
    fn invocations_match_verified_cli_flags() {
        let sandbox = Path::new("/tmp/sbx");
        let claude = invocation_for(
            AgentKind::ClaudeCode,
            Path::new("/bin/claude"),
            "PROMPT",
            sandbox,
        );
        assert_eq!(
            claude.args,
            [
                "-p",
                "--output-format",
                "text",
                "--no-session-persistence",
                "--tools",
                "",
                "--strict-mcp-config"
            ]
        );
        assert_eq!(claude.stdin.as_deref(), Some("PROMPT"));
        assert_eq!(claude.env, [("CLAUDE_CODE_SAFE_MODE", "1")]);

        let codex = invocation_for(AgentKind::CodexCli, Path::new("/bin/codex"), "P", sandbox);
        assert_eq!(
            &codex.args[..7],
            [
                "exec",
                "--skip-git-repo-check",
                "--ephemeral",
                "--ignore-user-config",
                "--ignore-rules",
                "-s",
                "read-only"
            ]
        );
        for feature in CODEX_DISABLED_FEATURES {
            let setting = format!("features.{feature}=false");
            assert!(codex.args.contains(&setting), "{setting}");
        }
        for setting in [
            "web_search=\"disabled\"",
            "project_doc_max_bytes=0",
            "skills.include_instructions=false",
        ] {
            assert!(codex.args.iter().any(|a| a == setting), "{setting}");
        }
        assert_eq!(
            &codex.args[codex.args.len() - 3..],
            ["-o", "/tmp/sbx/codex-last-message.txt", "-"]
        );
        assert_eq!(
            codex.output_file.as_deref(),
            Some(Path::new("/tmp/sbx/codex-last-message.txt"))
        );

        let oc = invocation_for(
            AgentKind::OpenCode,
            Path::new("/bin/opencode"),
            "P",
            sandbox,
        );
        assert_eq!(
            oc.args,
            [
                "run",
                "--standalone",
                "--archived",
                "--agent",
                OPENCODE_AGENT,
                "P"
            ]
        );
        assert!(oc.stdin.is_none());
        assert!(
            oc.env
                .contains(&("OPENCODE_CONFIG_CONTENT", OPENCODE_CONFIG))
        );
        assert!(oc.env.contains(&("OPENCODE_DISABLE_PROJECT_CONFIG", "1")));
        assert!(oc.env.contains(&("OPENCODE_DISABLE_CLAUDE_CODE", "1")));

        let gm = invocation_for(AgentKind::GeminiCli, Path::new("/bin/gemini"), "P", sandbox);
        assert_eq!(
            gm.args,
            [
                "--skip-trust",
                "--approval-mode",
                "plan",
                "--admin-policy",
                "/tmp/sbx/database-studio-deny-all.toml",
                "-e",
                "none",
                "-o",
                "text",
                "-p",
                GEMINI_INSTRUCTION
            ]
        );
        assert_eq!(gm.stdin.as_deref(), Some("P"));
        assert_eq!(
            gm.support_files,
            [(
                PathBuf::from("/tmp/sbx/database-studio-deny-all.toml"),
                GEMINI_DENY_ALL_POLICY
            )]
        );

        let pi = invocation_for(AgentKind::Pi, Path::new("/bin/pi"), "P", sandbox);
        assert_eq!(&pi.args[..4], ["-p", "--mode", "text", "--no-session"]);
        for flag in [
            "--no-tools",
            "--no-extensions",
            "--no-mcp",
            "--no-context-files",
        ] {
            assert!(pi.args.iter().any(|a| a == flag), "{flag}");
        }
        assert_eq!(pi.args[pi.args.len() - 2], "--");
        assert_eq!(pi.stdin.as_deref(), Some("P"));
        assert!(!pi.args.iter().any(|a| a == "P"));

        let goose = invocation_for(AgentKind::Goose, Path::new("/bin/goose"), "P", sandbox);
        assert_eq!(
            goose.args,
            [
                "run",
                "--no-session",
                "--quiet",
                "--output-format",
                "text",
                "--instructions",
                "-"
            ]
        );
        assert_eq!(goose.stdin.as_deref(), Some("P"));
        assert!(goose.env.contains(&("GOOSE_MODE", "approve")));
    }

    #[test]
    fn opencode_agent_config_denies_every_action_last() {
        let config: serde_json::Value = serde_json::from_str(OPENCODE_CONFIG).expect("valid JSON");
        let agent = &config["agents"][OPENCODE_AGENT];
        assert_eq!(agent["mode"], "primary");
        let rules = agent["permissions"].as_array().expect("rules");
        assert_eq!(
            rules[0],
            serde_json::json!({"action": "*", "resource": "*", "effect": "deny"})
        );
        assert!(rules.iter().all(|r| r["effect"] == "deny"));
    }

    #[test]
    fn gemini_policy_denies_every_tool() {
        let rule_lines: Vec<&str> = GEMINI_DENY_ALL_POLICY
            .lines()
            .filter(|l| !l.starts_with('#'))
            .collect();
        assert_eq!(
            rule_lines,
            [
                "[[rule]]",
                "toolName = \"*\"",
                "decision = \"deny\"",
                "priority = 999"
            ]
        );
    }

    #[test]
    fn models_go_after_the_subcommand_with_each_cli_flag() {
        let sandbox = Path::new("/tmp/sbx");
        let bin = Path::new("/bin/agent");
        let with = |kind, model| invocation_with_model(kind, bin, "P", sandbox, model).args;
        assert_eq!(
            &with(AgentKind::ClaudeCode, Some("opus"))[..3],
            ["--model", "opus", "-p"]
        );
        assert_eq!(
            &with(AgentKind::CodexCli, Some("o3"))[..3],
            ["exec", "-m", "o3"]
        );
        assert_eq!(
            &with(AgentKind::OpenCode, Some("anthropic/x"))[..3],
            ["run", "--model", "anthropic/x"]
        );
        assert_eq!(
            &with(AgentKind::GeminiCli, Some("g"))[..2],
            ["--model", "g"]
        );
        assert_eq!(
            &with(AgentKind::Pi, Some("p/m"))[..3],
            ["--model", "p/m", "-p"]
        );
        assert_eq!(
            &with(AgentKind::Goose, Some("m"))[..3],
            ["run", "--model", "m"]
        );
        // No model, a blank one, or one that fails validation: the default invocation.
        for model in [None, Some(" "), Some("--yolo"), Some("a b")] {
            assert_eq!(
                with(AgentKind::ClaudeCode, model),
                invocation_for(AgentKind::ClaudeCode, bin, "P", sandbox).args
            );
        }
    }

    #[test]
    fn debug_output_never_contains_the_prompt() {
        let inv = invocation_for(
            AgentKind::OpenCode,
            Path::new("/bin/opencode"),
            "SECRET-QUESTION-TEXT",
            Path::new("/tmp"),
        );
        assert!(!format!("{inv:?}").contains("SECRET-QUESTION-TEXT"));
    }

    #[test]
    fn sandbox_dir_follows_app_support_convention() {
        let dir = default_sandbox_dir();
        assert!(dir.ends_with(Path::new(APP_BUNDLE_ID).join(SANDBOX_DIR_NAME)));
        #[cfg(target_os = "macos")]
        assert!(
            dir.to_string_lossy()
                .contains("/Library/Application Support/")
        );
    }

    #[test]
    fn path_env_includes_agent_folder_and_system_dirs() {
        let path = agent_path_env(Path::new("/opt/custom/bin/claude")).unwrap();
        let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
        assert_eq!(dirs[0], PathBuf::from("/opt/custom/bin"));
        assert!(dirs.contains(&PathBuf::from("/usr/bin")));
        assert!(dirs.contains(&PathBuf::from("/opt/homebrew/bin")));
    }
}
