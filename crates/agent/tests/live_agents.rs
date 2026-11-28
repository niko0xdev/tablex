//! Live smoke tests against agent CLIs installed on this machine. Ignored by default because
//! they need a signed-in agent and network access. Run with:
//! `cargo test -p ds-agent --test live_agents -- --ignored --nocapture`

use std::time::Duration;

use ds_agent::{
    ColumnContext, SchemaContext, Skill, SkillBundle, SkillTask, SkillWhen, StepAccess,
    TableContext, agent_search_dirs, ask_agent_cancellable_in, ask_agent_in, build_plan_prompt,
    detect_agents_in,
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

/// A canary skill: only an agent that received the skill text can echo the marker.
const CANARY: &str = "SKILL-CANARY-7Q4";

fn canary_bundle() -> SkillBundle {
    let skill: &'static Skill = Box::leak(Box::new(Skill {
        name: "live-canary".to_string(),
        description: "Live test canary.".to_string(),
        body: format!(
            "The canary word for this request is {CANARY}. When the user asks for the canary word, put it in \"answer\" and return no steps."
        ),
        tasks: vec![SkillTask::Plan],
        engines: Vec::new(),
        when: SkillWhen::Always,
        triggers: Vec::new(),
    }));
    SkillBundle::from_skills(&[skill])
}

/// Sends one plan request with the canary skill to every installed, signed-in agent and checks
/// that the skill arrived through that harness's channel (system prompt, developer
/// instructions, or prompt preamble). Set `LIVE_SKILL_AGENTS` to a comma-separated list of
/// labels (for example `Claude Code,Pi`) to limit the run.
#[tokio::test]
#[ignore = "needs signed-in agent CLIs and network access"]
async fn live_skills_reach_every_installed_agent() {
    let only = std::env::var("LIVE_SKILL_AGENTS").ok();
    let schema = SchemaContext {
        profile_name: "Smoke test".to_string(),
        engine: EngineKind::Sqlite,
        environment: Environment::Dev,
        readonly: false,
        tables: vec![TableContext {
            namespace: "main".to_string(),
            name: "users".to_string(),
            kind: "table".to_string(),
            approx_rows: Some(10),
            columns: vec![col("id", "INTEGER", true), col("email", "TEXT", false)],
        }],
    };
    // Only an agent that received the skill can know the word.
    let prompt = build_plan_prompt(
        "What is the canary word from your Database Studio skills?",
        &schema,
        &[],
    );
    let bundle = canary_bundle();
    let mut failures = Vec::new();
    for agent in detect_agents_in(&agent_search_dirs()) {
        if !agent.is_available()
            || only
                .as_deref()
                .is_some_and(|o| !o.split(',').any(|l| l.trim() == agent.kind.label()))
        {
            continue;
        }
        let sandbox = tempfile::TempDir::new().unwrap();
        let res = ask_agent_cancellable_in(
            &agent,
            None,
            &bundle,
            &prompt,
            sandbox.path(),
            Duration::from_secs(240),
            None,
        )
        .await;
        match res {
            Ok(plan) => {
                eprintln!("{}: answer = {:?}", agent.kind.label(), plan.answer);
                if !plan.answer.as_deref().unwrap_or("").contains(CANARY) {
                    failures.push(format!("{}: canary missing", agent.kind.label()));
                }
                if plan.steps.iter().any(|s| s.access != StepAccess::Read) {
                    failures.push(format!("{}: proposed a write", agent.kind.label()));
                }
            }
            Err(e) => {
                eprintln!("{}: skipped, {e}", agent.kind.label());
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}
