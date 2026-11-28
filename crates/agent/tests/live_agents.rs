//! Live smoke tests against agent CLIs installed on this machine. Ignored by default because
//! they need a signed-in agent and network access. Run with:
//! `cargo test -p ds-agent --test live_agents -- --ignored --nocapture`

use std::time::Duration;

use ds_agent::{
    ColumnContext, SchemaContext, StepAccess, TableContext, agent_search_dirs, ask_agent_in,
    build_plan_prompt, detect_agents_in,
};
use ds_domain::{AgentKind, EngineKind, Environment};

fn col(name: &str, ty: &str, pk: bool) -> ColumnContext {
    ColumnContext {
        name: name.to_string(),
        data_type: ty.to_string(),
        nullable: !pk,
        is_primary_key: pk,
    }
}

#[tokio::test]
#[ignore = "needs a signed-in Claude Code CLI and network access"]
async fn live_claude_code_plan() {
    let detected = detect_agents_in(&agent_search_dirs());
    let Some(claude) = detected
        .into_iter()
        .find(|a| a.kind == AgentKind::ClaudeCode && a.is_available())
    else {
        eprintln!("Claude Code is not installed; skipping");
        return;
    };

    let schema = SchemaContext {
        profile_name: "Smoke test".to_string(),
        engine: EngineKind::Postgres,
        environment: Environment::Dev,
        readonly: false,
        tables: vec![TableContext {
            namespace: "public".to_string(),
            name: "users".to_string(),
            kind: "table".to_string(),
            approx_rows: Some(1000),
            columns: vec![
                col("id", "bigint", true),
                col("email", "text", false),
                col("created_at", "timestamptz", false),
            ],
        }],
    };
    let prompt = build_plan_prompt("How many users signed up in the last 7 days?", &schema, &[]);
    let sandbox = tempfile::TempDir::new().unwrap();
    let plan = ask_agent_in(&claude, &prompt, sandbox.path(), Duration::from_secs(180))
        .await
        .unwrap_or_else(|e| panic!("live Claude Code call failed: {e} ({:?})", e.remediation()));

    eprintln!("summary: {}", plan.summary);
    for step in &plan.steps {
        eprintln!(
            "step {}: {} [{:?}]\n  {}",
            step.index, step.title, step.access, step.sql
        );
    }
    assert!(!plan.steps.is_empty(), "expected at least one step");
    assert!(plan.steps.iter().all(|s| s.access == StepAccess::Read));
    assert!(
        plan.steps
            .iter()
            .any(|s| s.sql.to_ascii_lowercase().contains("users"))
    );
}
