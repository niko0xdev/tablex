//! Live end-to-end check of the AI-first flow against a real SQLite database:
//! a locally installed agent CLI plans from the schema only, and Database Studio executes
//! the approved read steps through the query service.
//!
//! Ignored by default because it needs an installed, signed-in agent CLI and network access:
//! `cargo test -p ds-engine --test live_agent_e2e -- --ignored --nocapture`
//! (set `DS_LIVE_AGENT=codex`, `opencode`, or `gemini` to try another installed CLI).

use ds_agent::{
    SchemaContext, StepAccess, StepPolicy, TableContext, build_plan_prompt, detect_agents,
    effective_mode, step_policy,
};
use ds_credential_store::MemorySecretStore;
use ds_domain::{
    AgentKind, AgentMode, ConnectionProfile, Environment, ExecuteOptions, SecretStore, TypedValue,
};
use ds_engine::AppServices;
use ds_local_storage::LocalRepository;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

#[tokio::test]
#[ignore = "needs an installed, signed-in agent CLI and network access"]
async fn agent_plans_from_schema_and_studio_runs_the_approved_reads() {
    let agents = detect_agents().await;
    // `DS_LIVE_AGENT=codex|opencode|gemini|claude` picks a specific CLI (default: Claude Code).
    let wanted = std::env::var("DS_LIVE_AGENT").unwrap_or_else(|_| "claude".to_string());
    let Some(agent) = agents
        .iter()
        .find(|a| a.kind.binary_name() == wanted && a.is_available())
        .or_else(|| {
            agents
                .iter()
                .find(|a| a.kind == AgentKind::ClaudeCode && a.is_available())
        })
        .or_else(|| agents.iter().find(|a| a.is_available()))
        .cloned()
    else {
        eprintln!("skipped: no agent CLI found on this machine");
        return;
    };
    eprintln!("agent: {} at {:?}", agent.kind.label(), agent.path);

    let dir = TempDir::new().unwrap();
    let repo = Arc::new(LocalRepository::open_at(dir.path().join("state.sqlite3")).unwrap());
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::new());
    let services = AppServices::from_parts(repo, secrets);

    let profile = ConnectionProfile::new_sqlite("acme-orders", dir.path().join("acme.sqlite3"));
    services.repo.upsert_profile(&profile).unwrap();
    let conn = services
        .orchestrator
        .connect_profile(&profile, None)
        .await
        .unwrap();
    for ddl in [
        "CREATE TABLE regions (id INTEGER PRIMARY KEY, name TEXT NOT NULL)",
        "CREATE TABLE orders (id INTEGER PRIMARY KEY, region_id INTEGER NOT NULL REFERENCES regions(id), status TEXT NOT NULL, total NUMERIC NOT NULL)",
    ] {
        conn.session.execute_dml(ddl, &[]).await.unwrap();
    }
    for (id, name) in [(1, "London"), (2, "Manchester"), (3, "Bristol")] {
        conn.session
            .execute_dml(
                "INSERT INTO regions (id, name) VALUES (?, ?)",
                &[TypedValue::Int(id), TypedValue::Text(name.to_string())],
            )
            .await
            .unwrap();
    }
    // London: 300 paid; Manchester: 150 paid; Bristol: 40 paid (+ one refunded order).
    for (id, region, status, total) in [
        (1, 1, "paid", 100),
        (2, 1, "paid", 200),
        (3, 2, "paid", 150),
        (4, 3, "paid", 40),
        (5, 3, "refunded", 999),
    ] {
        conn.session
            .execute_dml(
                "INSERT INTO orders (id, region_id, status, total) VALUES (?, ?, ?, ?)",
                &[
                    TypedValue::Int(id),
                    TypedValue::Int(region),
                    TypedValue::Text(status.to_string()),
                    TypedValue::Int(total),
                ],
            )
            .await
            .unwrap();
    }

    // Schema only: describe the tables, never read rows into the prompt.
    let objects = services
        .metadata
        .list_objects(profile.id, conn.generation, "main", &conn.session, true)
        .await
        .unwrap();
    let mut tables = Vec::new();
    for obj in &objects {
        let meta = services
            .metadata
            .describe_table(
                profile.id,
                conn.generation,
                "main",
                &obj.name,
                &conn.session,
                true,
            )
            .await
            .unwrap();
        tables.push(TableContext::from_table_meta(&meta));
    }
    let schema = SchemaContext {
        profile_name: profile.name.clone(),
        engine: profile.engine,
        environment: Environment::Local,
        readonly: false,
        tables,
    };
    let prompt = build_plan_prompt(
        "What is the total revenue from paid orders for each region, highest first?",
        &schema,
        &[],
    );
    assert!(
        !prompt.contains("Manchester"),
        "row data must not reach the prompt"
    );

    let plan = ds_agent::ask_agent(&agent, &prompt, Duration::from_secs(240))
        .await
        .expect("agent returns a parseable plan");
    eprintln!("plan: {}", plan.summary);
    for s in &plan.steps {
        eprintln!(
            "  [{:?}] {} :: {}",
            s.access,
            s.title,
            s.sql.replace('\n', " ")
        );
    }
    let reads: Vec<_> = plan
        .steps
        .iter()
        .filter(|s| s.access == StepAccess::Read)
        .collect();
    assert!(!reads.is_empty(), "the plan should contain a read step");

    // Plan mode: every read waits for approval; we approve and run them here.
    let mut saw_london_total = false;
    for step in reads {
        assert_eq!(
            step_policy(step, AgentMode::Plan, Environment::Local, false),
            StepPolicy::NeedsApproval
        );
        let result = services
            .query
            .execute_sql(
                &conn.profile,
                &conn.session,
                conn.generation,
                &step.sql,
                Some(0),
                false,
                ExecuteOptions::default(),
            )
            .await
            .expect("approved read executes");
        assert!(result.error.is_none(), "step failed: {:?}", result.error);
        for set in &result.result_sets {
            for row in &set.rows {
                let cells: Vec<String> = row.cells.iter().map(|c| c.display_full()).collect();
                eprintln!("    {}", cells.join(" | "));
                if cells.iter().any(|c| c == "London") && cells.iter().any(|c| c.starts_with("300"))
                {
                    saw_london_total = true;
                }
            }
        }
    }
    assert!(
        saw_london_total,
        "London's paid total (300) should appear in the results"
    );

    // The same plan on production with Act requested: reads still wait, writes are blocked.
    for step in &plan.steps {
        let mode = effective_mode(AgentMode::Act, Environment::Production);
        assert_eq!(mode, AgentMode::Plan);
        let policy = step_policy(step, mode, Environment::Production, true);
        match step.access {
            StepAccess::Read => assert_ne!(policy, StepPolicy::AutoRun),
            StepAccess::Write => assert!(matches!(policy, StepPolicy::Blocked { .. })),
        }
    }
    services.shutdown().await;
}
