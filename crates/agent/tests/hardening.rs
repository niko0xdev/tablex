//! Hardened agent launches, checked with real stub executables: each harness must receive its
//! no-tools and isolation switches on the real process, or the stub exits with an error.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ds_agent::{
    AgentError, AgentInvocation, DetectedAgent, GEMINI_DENY_ALL_POLICY, GEMINI_POLICY_FILE,
    SignInState, ask_agent_in, run_agent,
};
use ds_domain::AgentKind;
use tempfile::TempDir;

const PLAN_JSON: &str = r#"{"summary":"Count users","answer":null,"steps":[{"title":"Count","sql":"SELECT count(*) FROM users","rationale":"Direct count"}],"follow_ups":[]}"#;

fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Runs a stub for `kind` that exits 0 and replies with a plan only when `checks` pass.
/// `$args` holds every argument on its own line, wrapped in blank lines, so a check can look
/// for an exact argument with `*"\n--flag\n"*`.
async fn run_hardening_stub(kind: AgentKind, name: &str, checks: &str, sandbox: &Path) {
    let bin = TempDir::new().unwrap();
    let body = format!(
        "cat > /dev/null\n\
         nl='\n'\n\
         args=\"$nl\"; out=''; policy=''; prev=''\n\
         for a in \"$@\"; do\n\
           args=\"$args$a$nl\"\n\
           case \"$prev\" in\n\
             -o) case \"$a\" in /*) out=\"$a\";; esac;;\n\
             --admin-policy) policy=\"$a\";;\n\
           esac\n\
           prev=\"$a\"\n\
         done\n\
         has() {{ case \"$args\" in *\"$nl$1$nl\"*) return 0;; *) echo \"missing $1\" >&2; exit 20;; esac; }}\n\
         {checks}\n\
         if [ -n \"$out\" ]; then printf '%s' '{PLAN_JSON}' > \"$out\"; else printf '%s' '{PLAN_JSON}'; fi"
    );
    let agent = DetectedAgent {
        kind,
        path: Some(write_script(bin.path(), name, &body)),
        version: None,
        sign_in: SignInState::Ready,
    };
    let plan = ask_agent_in(&agent, "How many users?", sandbox, Duration::from_secs(20))
        .await
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(plan.steps.len(), 1, "{name}");
}

#[tokio::test]
async fn claude_runs_in_safe_mode_with_no_tools_or_mcp_servers() {
    let sandbox = TempDir::new().unwrap();
    let checks = "has --strict-mcp-config\n\
                  has --tools\n\
                  case \"$args\" in *\"$nl--tools$nl$nl\"*) ;; *) echo 'tools not empty' >&2; exit 21;; esac\n\
                  [ \"$CLAUDE_CODE_SAFE_MODE\" = 1 ] || exit 22";
    run_hardening_stub(AgentKind::ClaudeCode, "claude", checks, sandbox.path()).await;
}

#[tokio::test]
async fn codex_ignores_user_config_and_switches_off_tool_features() {
    let sandbox = TempDir::new().unwrap();
    let checks = "has --ignore-user-config\n\
                  has --ignore-rules\n\
                  has read-only\n\
                  has --ephemeral\n\
                  has features.shell_tool=false\n\
                  has features.unified_exec=false\n\
                  has features.apps=false\n\
                  has features.code_mode_host=false\n\
                  has 'web_search=\"disabled\"'\n\
                  has project_doc_max_bytes=0\n\
                  has skills.include_instructions=false";
    run_hardening_stub(AgentKind::CodexCli, "codex", checks, sandbox.path()).await;
}

#[tokio::test]
async fn opencode_uses_a_private_server_and_a_deny_all_agent() {
    let sandbox = TempDir::new().unwrap();
    let checks = "has --standalone\n\
                  has --agent\n\
                  has database-studio\n\
                  case \"$OPENCODE_CONFIG_CONTENT\" in *'\"database-studio\"'*'\"action\":\"*\",\"resource\":\"*\",\"effect\":\"deny\"'*) ;; *) exit 21;; esac\n\
                  [ \"$OPENCODE_DISABLE_PROJECT_CONFIG\" = 1 ] || exit 22\n\
                  [ \"$OPENCODE_DISABLE_CLAUDE_CODE\" = 1 ] || exit 23";
    run_hardening_stub(AgentKind::OpenCode, "opencode", checks, sandbox.path()).await;
}

#[tokio::test]
async fn gemini_trusts_only_the_sandbox_and_loads_the_deny_all_policy() {
    let sandbox = TempDir::new().unwrap();
    let checks = "has --skip-trust\n\
                  has plan\n\
                  has none\n\
                  [ -f \"$policy\" ] || { echo 'no policy file' >&2; exit 21; }\n\
                  grep -qx 'toolName = \"\\*\"' \"$policy\" || exit 22\n\
                  grep -qx 'decision = \"deny\"' \"$policy\" || exit 23";
    run_hardening_stub(AgentKind::GeminiCli, "gemini", checks, sandbox.path()).await;

    let policy = sandbox.path().join(GEMINI_POLICY_FILE);
    assert_eq!(
        std::fs::read_to_string(&policy).unwrap(),
        GEMINI_DENY_ALL_POLICY
    );
    let mode = std::fs::metadata(&policy).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[tokio::test]
async fn a_planted_policy_link_is_replaced_and_its_target_untouched() {
    let sandbox = TempDir::new().unwrap();
    let elsewhere = TempDir::new().unwrap();
    let target = elsewhere.path().join("allow-all.toml");
    std::fs::write(&target, "decision = \"allow\"\n").unwrap();
    std::os::unix::fs::symlink(&target, sandbox.path().join(GEMINI_POLICY_FILE)).unwrap();

    let checks = "grep -qx 'decision = \"deny\"' \"$policy\" || exit 21";
    run_hardening_stub(AgentKind::GeminiCli, "gemini", checks, sandbox.path()).await;

    let policy = sandbox.path().join(GEMINI_POLICY_FILE);
    assert!(
        !std::fs::symlink_metadata(&policy)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "decision = \"allow\"\n"
    );
}

#[tokio::test]
async fn support_files_outside_the_sandbox_are_refused() {
    let bin = TempDir::new().unwrap();
    let sandbox = TempDir::new().unwrap();
    let elsewhere = TempDir::new().unwrap();
    let ok = write_script(
        bin.path(),
        "ok",
        "cat > /dev/null\necho '{\"answer\":\"x\"}'",
    );
    for path in [
        elsewhere.path().join("policy.toml"),
        sandbox.path().join("nested").join("policy.toml"),
        sandbox.path().join("..").join("policy.toml"),
    ] {
        let inv = AgentInvocation {
            program: ok.clone(),
            args: vec![],
            stdin: Some("q".to_string()),
            output_file: None,
            env: Vec::new(),
            support_files: vec![(path.clone(), "x")],
        };
        let err = run_agent(&inv, sandbox.path(), Duration::from_secs(20))
            .await
            .unwrap_err();
        assert!(matches!(err, AgentError::Io(_)), "{path:?}: {err:?}");
        assert!(!path.exists(), "{path:?} written");
    }
}
