//! Detection and process execution tests using real stub executables (no mocked logic).

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ds_agent::{
    AgentCancel, AgentError, AgentInvocation, ColumnContext, DetectedAgent, SchemaContext,
    SignInState, SkillBundle, StepAccess, TableContext, ask_agent_cancellable_in, ask_agent_in,
    detect_agents_in, invocation_for, run_agent, run_agent_cancellable, summarise_in,
};
use ds_domain::{AgentKind, EngineKind, Environment};
use tempfile::TempDir;

const PLAN_JSON: &str = r#"{"summary":"Count users","answer":null,"steps":[{"title":"Count","sql":"SELECT count(*) FROM users","rationale":"Direct count"}],"follow_ups":["By month?"]}"#;

fn write_script(dir: &Path, name: &str, body: &str, mode: u32) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

#[test]
fn detects_only_executable_stubs() {
    let bin = TempDir::new().unwrap();
    let other = TempDir::new().unwrap();
    write_script(bin.path(), "claude", "echo 1", 0o755);
    write_script(other.path(), "gemini", "echo 1", 0o755);
    write_script(bin.path(), "codex", "echo 1", 0o644);
    // A directory named like an agent must not count either.
    std::fs::create_dir(bin.path().join("opencode")).unwrap();

    let found = detect_agents_in(&[bin.path().to_path_buf(), other.path().to_path_buf()]);
    assert_eq!(found.len(), AgentKind::ALL.len());
    let kinds: Vec<AgentKind> = found.iter().map(|a| a.kind).collect();
    assert_eq!(
        kinds,
        AgentKind::ALL.to_vec(),
        "one entry per kind, in ALL order"
    );

    let by_kind = |k: AgentKind| found.iter().find(|a| a.kind == k).unwrap();
    assert_eq!(
        by_kind(AgentKind::ClaudeCode).path.as_deref(),
        Some(bin.path().join("claude").as_path())
    );
    assert_eq!(
        by_kind(AgentKind::GeminiCli).path.as_deref(),
        Some(other.path().join("gemini").as_path())
    );
    assert!(
        !by_kind(AgentKind::CodexCli).is_available(),
        "non-executable codex ignored"
    );
    assert!(!by_kind(AgentKind::OpenCode).is_available());
    assert!(found.iter().all(|a| a.version.is_none()));
}

#[test]
fn detects_symlinked_executables() {
    let real = TempDir::new().unwrap();
    let bin = TempDir::new().unwrap();
    let target = write_script(real.path(), "claude-2.1", "echo 1", 0o755);
    std::os::unix::fs::symlink(&target, bin.path().join("claude")).unwrap();
    let found = detect_agents_in(&[bin.path().to_path_buf()]);
    assert!(found[0].is_available());
}

#[tokio::test]
async fn runs_stub_agent_over_stdin_and_parses_plan() {
    let bin = TempDir::new().unwrap();
    let sandbox = TempDir::new().unwrap();
    // The stub requires a prompt on stdin, checks its environment was cleared, and replies.
    let body = format!(
        "input=$(cat)\n\
         case \"$input\" in *'How many users'*) ;; *) echo 'no prompt on stdin' >&2; exit 3;; esac\n\
         if [ -n \"$CARGO_MANIFEST_DIR\" ]; then echo 'environment leaked' >&2; exit 4; fi\n\
         if [ \"$TERM\" != dumb ] || [ \"$NO_COLOR\" != 1 ]; then echo 'bad terminal env' >&2; exit 5; fi\n\
         if [ \"$(pwd -P)\" != \"$(cd '{}' && pwd -P)\" ]; then echo 'wrong cwd' >&2; exit 6; fi\n\
         printf 'Plan follows\\n```json\\n%s\\n```\\n' '{PLAN_JSON}'",
        sandbox.path().display()
    );
    let claude = write_script(bin.path(), "claude", &body, 0o755);

    // Cargo sets this for the test process; the cleared environment must not pass it on.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());

    let agent = DetectedAgent {
        kind: AgentKind::ClaudeCode,
        path: Some(claude),
        version: None,
        sign_in: SignInState::Ready,
    };
    let plan = ask_agent_in(
        &agent,
        "How many users are there?",
        sandbox.path(),
        Duration::from_secs(20),
    )
    .await
    .unwrap();
    assert_eq!(plan.summary, "Count users");
    assert_eq!(plan.steps.len(), 1);
    assert_eq!(plan.steps[0].sql, "SELECT count(*) FROM users");
    assert_eq!(plan.steps[0].access, StepAccess::Read);
    assert_eq!(plan.follow_ups, vec!["By month?".to_string()]);
}

#[tokio::test]
async fn codex_reply_is_read_from_output_file() {
    let bin = TempDir::new().unwrap();
    let sandbox = TempDir::new().unwrap();
    // Mirrors `codex exec ... -o <file> -`: noisy stdout, final message in the -o file.
    let body = format!(
        "cat > /dev/null\n\
         out=''\n\
         while [ $# -gt 0 ]; do if [ \"$1\" = -o ]; then out=\"$2\"; shift; fi; shift; done\n\
         [ -n \"$out\" ] || exit 9\n\
         echo 'progress: thinking...'\n\
         printf '%s' '{PLAN_JSON}' > \"$out\""
    );
    let codex = write_script(bin.path(), "codex", &body, 0o755);
    let invocation = invocation_for(AgentKind::CodexCli, &codex, "prompt", sandbox.path());
    let reply = run_agent(&invocation, sandbox.path(), Duration::from_secs(20))
        .await
        .unwrap();
    assert_eq!(reply, PLAN_JSON);
    assert!(
        !sandbox.path().join("codex-last-message.txt").exists(),
        "reply file removed after reading"
    );
}

#[tokio::test]
async fn opencode_prompt_is_an_argument_and_ansi_is_stripped() {
    let bin = TempDir::new().unwrap();
    let sandbox = TempDir::new().unwrap();
    let body = "[ \"$1\" = run ] && [ \"$2\" = --standalone ] && [ \"$3\" = --archived ] || exit 7\n\
                [ \"$4\" = --agent ] && [ \"$5\" = database-studio ] || exit 9\n\
                case \"$OPENCODE_CONFIG_CONTENT\" in *'\"effect\":\"deny\"'*) ;; *) exit 10;; esac\n\
                case \"$6\" in '<skills>'*'<skill name=\"result-summary-privacy\">'*'the question'*) ;; *) exit 8;; esac\n\
                printf '\\033[32m{\"answer\":\"Done\",\"follow_ups\":[]}\\033[0m\\n'";
    let opencode = write_script(bin.path(), "opencode", body, 0o755);
    let agent = DetectedAgent {
        kind: AgentKind::OpenCode,
        path: Some(opencode),
        version: None,
        sign_in: SignInState::Ready,
    };
    let summary = summarise_in(
        &agent,
        None,
        &SkillBundle::for_summary(),
        "the question",
        sandbox.path(),
        Duration::from_secs(20),
    )
    .await
    .unwrap();
    assert_eq!(summary.answer, "Done");
}

#[tokio::test]
async fn exit_failure_reports_stderr_tail_and_sign_in_hint() {
    let bin = TempDir::new().unwrap();
    let sandbox = TempDir::new().unwrap();
    let gemini = write_script(
        bin.path(),
        "gemini",
        "cat > /dev/null\necho 'Error: please run gemini to log in (auth required)' >&2\nexit 41",
        0o755,
    );
    let agent = DetectedAgent {
        kind: AgentKind::GeminiCli,
        path: Some(gemini),
        version: None,
        sign_in: SignInState::Ready,
    };
    let err = ask_agent_in(&agent, "q", sandbox.path(), Duration::from_secs(20))
        .await
        .unwrap_err();
    match &err {
        AgentError::ExitFailure { code, stderr_tail } => {
            assert_eq!(*code, Some(41));
            assert!(stderr_tail.contains("auth required"));
        }
        other => panic!("expected ExitFailure, got {other:?}"),
    }
    assert_eq!(
        err.remediation_for(AgentKind::GeminiCli).unwrap(),
        "Sign in with `gemini` in Terminal first, then try again."
    );
}

#[tokio::test]
async fn garbage_output_is_invalid_reply_and_empty_output_is_rejected() {
    let bin = TempDir::new().unwrap();
    let sandbox = TempDir::new().unwrap();
    let chatty = write_script(
        bin.path(),
        "chatty",
        "cat > /dev/null\necho 'I would rather not.'",
        0o755,
    );
    let agent = DetectedAgent {
        kind: AgentKind::ClaudeCode,
        path: Some(chatty),
        version: None,
        sign_in: SignInState::Ready,
    };
    assert!(matches!(
        ask_agent_in(&agent, "q", sandbox.path(), Duration::from_secs(20)).await,
        Err(AgentError::InvalidReply { .. })
    ));

    let silent = write_script(bin.path(), "silent", "cat > /dev/null", 0o755);
    let inv = AgentInvocation {
        program: silent,
        args: vec![],
        stdin: Some("q".to_string()),
        output_file: None,
        env: Vec::new(),
        support_files: Vec::new(),
    };
    assert!(matches!(
        run_agent(&inv, sandbox.path(), Duration::from_secs(20)).await,
        Err(AgentError::InvalidReply { .. })
    ));
}

#[tokio::test]
async fn slow_agent_times_out_and_is_killed() {
    let bin = TempDir::new().unwrap();
    let sandbox = TempDir::new().unwrap();
    let sleeper = write_script(bin.path(), "sleeper", "exec sleep 30", 0o755);
    let inv = AgentInvocation {
        program: sleeper,
        args: vec![],
        stdin: Some("q".to_string()),
        output_file: None,
        env: Vec::new(),
        support_files: Vec::new(),
    };
    let started = Instant::now();
    let err = run_agent(&inv, sandbox.path(), Duration::from_millis(500))
        .await
        .unwrap_err();
    assert_eq!(err, AgentError::Timeout { secs: 1 });
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "returned promptly after the timeout"
    );
}

#[tokio::test]
async fn missing_binary_is_not_installed() {
    let agent = DetectedAgent {
        kind: AgentKind::OpenCode,
        path: None,
        version: None,
        sign_in: SignInState::Ready,
    };
    let sandbox = TempDir::new().unwrap();
    let err = ask_agent_in(&agent, "q", sandbox.path(), Duration::from_secs(1))
        .await
        .unwrap_err();
    assert_eq!(err, AgentError::NotInstalled(AgentKind::OpenCode));
}

#[tokio::test]
async fn sandbox_is_created_with_owner_only_permissions() {
    let root = TempDir::new().unwrap();
    let sandbox = root.path().join("nested").join("agent-sandbox");
    let bin = TempDir::new().unwrap();
    let ok = write_script(
        bin.path(),
        "ok",
        "cat > /dev/null\necho '{\"answer\":\"x\"}'",
        0o755,
    );
    let inv = AgentInvocation {
        program: ok,
        args: vec![],
        stdin: Some("q".to_string()),
        output_file: None,
        env: Vec::new(),
        support_files: Vec::new(),
    };
    run_agent(&inv, &sandbox, Duration::from_secs(20))
        .await
        .unwrap();
    let mode = std::fs::metadata(&sandbox).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
}

#[test]
fn bundle_id_matches_local_storage() {
    assert_eq!(ds_agent::APP_BUNDLE_ID, ds_local_storage::DEFAULT_BUNDLE_ID);
}

fn process_alive(pid: &str) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[tokio::test]
async fn cancelling_stops_the_agent_and_its_children() {
    let bin = TempDir::new().unwrap();
    let sandbox = TempDir::new().unwrap();
    let pids = TempDir::new().unwrap();
    let pid_file = pids.path().join("grandchild.pid");
    // The stub starts a long-running child of its own, records its pid, and waits.
    let body = format!(
        "cat > /dev/null\nsleep 30 &\necho $! > '{}'\nwait",
        pid_file.display()
    );
    let slow = write_script(bin.path(), "slow", &body, 0o755);
    let inv = AgentInvocation {
        program: slow,
        args: vec![],
        stdin: Some("q".to_string()),
        output_file: None,
        env: Vec::new(),
        support_files: Vec::new(),
    };
    let cancel = AgentCancel::new();
    let trigger = cancel.clone();
    let pid_path = pid_file.clone();
    tokio::spawn(async move {
        // Cancel once the grandchild is running.
        for _ in 0..200 {
            if pid_path.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        trigger.cancel();
    });
    let started = Instant::now();
    let err = run_agent_cancellable(&inv, sandbox.path(), Duration::from_secs(60), Some(&cancel))
        .await
        .unwrap_err();
    assert_eq!(err, AgentError::Cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "returned promptly after cancelling"
    );
    let grandchild = std::fs::read_to_string(&pid_file).unwrap();
    let grandchild = grandchild.trim();
    let mut alive = true;
    for _ in 0..100 {
        alive = process_alive(grandchild);
        if !alive {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!alive, "the agent's child process was killed too");
}

#[tokio::test]
async fn a_cancelled_handle_never_starts_the_agent() {
    let bin = TempDir::new().unwrap();
    let sandbox = TempDir::new().unwrap();
    let marker = sandbox.path().join("started");
    let body = format!("touch '{}'\necho '{{\"answer\":\"x\"}}'", marker.display());
    let agent = DetectedAgent {
        kind: AgentKind::ClaudeCode,
        path: Some(write_script(bin.path(), "claude", &body, 0o755)),
        version: None,
        sign_in: SignInState::Ready,
    };
    let cancel = AgentCancel::new();
    cancel.cancel();
    let err = ask_agent_cancellable_in(
        &agent,
        None,
        &SkillBundle::default(),
        "q",
        sandbox.path(),
        Duration::from_secs(5),
        Some(&cancel),
    )
    .await
    .unwrap_err();
    assert_eq!(err, AgentError::Cancelled);
    assert!(!marker.exists(), "the agent was not started");
    assert!(err.remediation().is_none());
}

fn sqlite_schema() -> SchemaContext {
    SchemaContext {
        profile_name: "Local".to_string(),
        engine: EngineKind::Sqlite,
        environment: Environment::Dev,
        readonly: false,
        tables: vec![TableContext {
            namespace: "main".to_string(),
            name: "users".to_string(),
            kind: "table".to_string(),
            approx_rows: Some(10),
            columns: vec![ColumnContext {
                name: "id".to_string(),
                data_type: "INTEGER".to_string(),
                nullable: false,
                is_primary_key: true,
            }],
        }],
    }
}

/// Runs a stub agent that exits 0 only when its arguments and stdin match `checks`, then
/// replies with a plan. Proves the skills reach the real process on the expected channel.
async fn run_skill_stub(kind: AgentKind, name: &str, checks: &str) {
    let bin = TempDir::new().unwrap();
    let sandbox = TempDir::new().unwrap();
    let body = format!(
        "input=$(cat)\n\
         sys=''; dev=''; out=''\n\
         while [ $# -gt 0 ]; do\n\
           case \"$1\" in\n\
             --append-system-prompt) sys=\"$2\"; shift;;\n\
             -c) case \"$2\" in developer_instructions=*) dev=\"$2\";; esac; shift;;\n\
             -o) case \"$2\" in /*) out=\"$2\";; esac; shift;;\n\
           esac\n\
           shift\n\
         done\n\
         {checks}\n\
         if [ -n \"$out\" ]; then printf '%s' '{PLAN_JSON}' > \"$out\"; else printf '%s' '{PLAN_JSON}'; fi"
    );
    let agent = DetectedAgent {
        kind,
        path: Some(write_script(bin.path(), name, &body, 0o755)),
        version: None,
        sign_in: SignInState::Ready,
    };
    let skills = SkillBundle::for_plan("How many users?", &sqlite_schema());
    assert!(skills.names().contains(&"sql-sqlite"));
    let plan = ask_agent_cancellable_in(
        &agent,
        None,
        &skills,
        "How many users?",
        sandbox.path(),
        Duration::from_secs(20),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(plan.steps.len(), 1, "{name}");
}

#[tokio::test]
async fn claude_receives_skills_as_appended_system_prompt() {
    let checks = "case \"$sys\" in '<skills>'*'<skill name=\"sql-sqlite\">'*) ;; *) echo 'no skills' >&2; exit 11;; esac\n\
                  case \"$input\" in *'<skills>'*) echo 'skills duplicated in prompt' >&2; exit 12;; esac\n\
                  case \"$input\" in 'How many users?') ;; *) echo 'prompt changed' >&2; exit 13;; esac";
    run_skill_stub(AgentKind::ClaudeCode, "claude", checks).await;
}

#[tokio::test]
async fn codex_receives_skills_as_developer_instructions() {
    let checks = "case \"$dev\" in 'developer_instructions=\"<skills>\\n'*'<skill name=\\\"sql-sqlite\\\">'*) ;; *) echo \"bad dev: $dev\" >&2; exit 11;; esac\n\
                  case \"$input\" in *'<skills>'*) echo 'skills duplicated in prompt' >&2; exit 12;; esac";
    run_skill_stub(AgentKind::CodexCli, "codex", checks).await;
}

#[tokio::test]
async fn gemini_pi_and_goose_receive_skills_before_the_prompt_on_stdin() {
    let checks = "case \"$input\" in '<skills>'*'<skill name=\"sql-sqlite\">'*'</skills>'*'How many users?') ;; *) echo 'no preamble' >&2; exit 11;; esac\n\
                  [ -z \"$sys\" ] && [ -z \"$dev\" ] || exit 12";
    run_skill_stub(AgentKind::GeminiCli, "gemini", checks).await;
    run_skill_stub(AgentKind::Pi, "pi", checks).await;
    run_skill_stub(AgentKind::Goose, "goose", checks).await;
}
