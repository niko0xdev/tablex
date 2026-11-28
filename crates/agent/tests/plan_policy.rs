//! Classification, reply parsing, and step policy tests.

use ds_agent::{
    AgentError, PlanStep, StepAccess, StepPolicy, classify_sql_access, effective_mode,
    parse_agent_reply, parse_summary_reply, step_policy,
};
use ds_domain::{AgentMode, Environment};

use StepAccess::{Read, Write};

#[test]
fn classification_table() {
    let cases: &[(&str, StepAccess)] = &[
        // Plain reads
        ("SELECT * FROM users LIMIT 200", Read),
        ("  select count(*) from orders;  ", Read),
        ("(SELECT 1) UNION (SELECT 2)", Read),
        (
            "WITH recent AS (SELECT * FROM orders WHERE created_at > now() - interval '7 days') SELECT count(*) FROM recent",
            Read,
        ),
        (
            "WITH RECURSIVE t(n) AS (VALUES (1) UNION ALL SELECT n + 1 FROM t WHERE n < 5) SELECT * FROM t",
            Read,
        ),
        ("EXPLAIN SELECT * FROM users", Read),
        ("EXPLAIN QUERY PLAN SELECT * FROM users", Read),
        ("EXPLAIN ANALYZE SELECT * FROM users", Read),
        ("EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) SELECT 1", Read),
        ("EXPLAIN UPDATE users SET active = false WHERE id = 1", Read),
        ("SHOW search_path", Read),
        ("SHOW CREATE TABLE users", Read),
        ("DESCRIBE users", Read),
        ("DESC users", Read),
        ("VALUES (1, 'a'), (2, 'b')", Read),
        ("TABLE users", Read),
        ("PRAGMA table_info(users)", Read),
        ("PRAGMA main.index_list('users')", Read),
        ("-- leading comment\nSELECT 1", Read),
        ("/* block */ SELECT 1 /* trailing */", Read),
        ("SELECT 'DELETE FROM users; DROP TABLE x' AS label", Read),
        ("SELECT \"update\" FROM audit_log", Read),
        ("SELECT $$ ; DELETE FROM t; $$ AS body", Read),
        ("SELECT updated_at, inserted_by FROM users", Read),
        ("SELECT 1;", Read),
        // Writes and anything that is not clearly read-only
        ("UPDATE users SET name = 'x' WHERE id = 1", Write),
        ("DELETE FROM users WHERE id = 1", Write),
        ("INSERT INTO users (name) VALUES ('a')", Write),
        ("REPLACE INTO users VALUES (1)", Write),
        (
            "MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE",
            Write,
        ),
        ("DROP TABLE users", Write),
        ("TRUNCATE users", Write),
        ("ALTER TABLE users ADD COLUMN x int", Write),
        ("CREATE INDEX idx ON users(email)", Write),
        ("GRANT SELECT ON users TO bob", Write),
        ("VACUUM", Write),
        ("BEGIN", Write),
        ("SET search_path = public", Write),
        ("CALL refresh_stats()", Write),
        ("COPY users TO STDOUT", Write),
        (
            "WITH gone AS (DELETE FROM sessions WHERE expires_at < now() RETURNING id) SELECT count(*) FROM gone",
            Write,
        ),
        (
            "WITH moved AS (INSERT INTO archive SELECT * FROM logs RETURNING 1) SELECT count(*) FROM moved",
            Write,
        ),
        (
            "WITH x AS (UPDATE t SET a = 1 RETURNING *) SELECT * FROM x",
            Write,
        ),
        ("EXPLAIN ANALYZE UPDATE users SET active = false", Write),
        ("EXPLAIN (ANALYZE) DELETE FROM users WHERE id = 1", Write),
        ("EXPLAIN ANALYSE INSERT INTO t VALUES (1)", Write),
        ("PRAGMA journal_mode = WAL", Write),
        ("PRAGMA main.user_version=7", Write),
        ("PRAGMA wal_checkpoint(TRUNCATE)", Write),
        ("PRAGMA optimize", Write),
        ("SELECT 1; SELECT 2", Write),
        ("SELECT 1; DELETE FROM users", Write),
        ("SELECT * FROM users /* ; */ ; DELETE FROM users", Write),
        ("SELECT 1 -- harmless\n; DELETE FROM users", Write),
        ("/* SELECT */ DELETE FROM users", Write),
        ("-- SELECT 1\nDELETE FROM users WHERE id = 2", Write),
        ("SELECT * INTO backup_users FROM users", Write),
        ("SELECT * FROM users WHERE id = 1 FOR UPDATE", Write),
        // Backslash handling differs by dialect: either reading hiding a write means Write.
        ("SELECT 'a\\' , '; DELETE FROM t; -- '", Write),
        ("SELECT 'a\\'; DELETE FROM t; --'", Write),
        ("SELECT 'C:\\\\temp' AS path", Read),
        ("", Write),
        ("   -- only a comment", Write),
        ("WHATEVER users", Write),
    ];
    assert!(cases.len() >= 20);
    let mut failures = Vec::new();
    for (sql, expected) in cases {
        let got = classify_sql_access(sql);
        if got != *expected {
            failures.push(format!("{sql:?}: expected {expected:?}, got {got:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "misclassified:\n{}",
        failures.join("\n")
    );
}

#[test]
fn parses_fenced_json_reply() {
    let raw = "Here is the plan:\n```json\n{\n  \"summary\": \"Count new users\",\n  \"answer\": null,\n  \"steps\": [\n    {\"title\": \"Count\", \"sql\": \"SELECT count(*) FROM users WHERE created_at > now() - interval '7 days';\", \"rationale\": \"Direct count\"}\n  ],\n  \"follow_ups\": [\"By day?\"]\n}\n```\nLet me know!";
    let plan = parse_agent_reply(raw).unwrap();
    assert_eq!(plan.summary, "Count new users");
    assert_eq!(plan.answer, None);
    assert_eq!(plan.steps.len(), 1);
    let step = &plan.steps[0];
    assert_eq!(step.index, 0);
    assert_eq!(step.title, "Count");
    assert!(!step.sql.ends_with(';'), "trailing semicolon trimmed");
    assert_eq!(step.rationale.as_deref(), Some("Direct count"));
    assert_eq!(step.access, StepAccess::Read);
    assert_eq!(plan.follow_ups, vec!["By day?".to_string()]);
}

#[test]
fn parses_prose_wrapped_reply_with_nested_braces_in_strings() {
    let raw = r#"Sure {not json} thing. {"summary":"Find JSON rows","answer":"Looks for {\"a\": 1} payloads","steps":[{"title":"Search","sql":"SELECT * FROM events WHERE payload::text LIKE '%{\"a\": 1}%' AND note <> '}' LIMIT 200"}],"follow_ups":[]} trailing words {"#;
    let plan = parse_agent_reply(raw).unwrap();
    assert_eq!(plan.summary, "Find JSON rows");
    assert_eq!(
        plan.answer.as_deref(),
        Some("Looks for {\"a\": 1} payloads")
    );
    assert_eq!(plan.steps.len(), 1);
    assert!(plan.steps[0].sql.contains("'}'"));
    assert_eq!(plan.steps[0].access, StepAccess::Read);
}

#[test]
fn defaults_missing_fields_and_drops_empty_steps() {
    let raw =
        r#"{"steps":[{"sql":"  "},{"title":"","sql":"DELETE FROM sessions"},{"sql":"SELECT 1"}]}"#;
    let plan = parse_agent_reply(raw).unwrap();
    assert_eq!(plan.summary, "");
    assert_eq!(plan.answer, None);
    assert!(plan.follow_ups.is_empty());
    assert_eq!(plan.steps.len(), 2);
    assert_eq!(plan.steps[0].index, 0);
    assert_eq!(plan.steps[0].title, "Step 1");
    assert_eq!(plan.steps[0].access, StepAccess::Write);
    assert!(
        plan.steps[0]
            .destructive_reason
            .as_deref()
            .unwrap()
            .contains("no WHERE clause")
    );
    assert_eq!(plan.steps[1].index, 1);
    assert_eq!(plan.steps[1].title, "Step 2");
    assert_eq!(plan.steps[1].destructive_reason, None);
}

#[test]
fn answer_only_reply_is_a_valid_plan() {
    let plan = parse_agent_reply(
        r#"{"summary":"Not answerable","answer":"Bảng này không có cột ngày tạo.","steps":[]}"#,
    )
    .unwrap();
    assert!(plan.steps.is_empty());
    assert_eq!(
        plan.answer.as_deref(),
        Some("Bảng này không có cột ngày tạo.")
    );
}

#[test]
fn skips_unrelated_objects_before_the_plan() {
    let raw =
        r#"{"note":"thinking"} then {"summary":"s","steps":[{"title":"t","sql":"SELECT 2"}]}"#;
    let plan = parse_agent_reply(raw).unwrap();
    assert_eq!(plan.summary, "s");
    assert_eq!(plan.steps[0].sql, "SELECT 2");
}

#[test]
fn garbage_is_an_invalid_reply() {
    for raw in [
        "",
        "I cannot help with that.",
        "{\"summary\": \"unterminated\"",
        "{\"foo\": 1}",
    ] {
        match parse_agent_reply(raw) {
            Err(AgentError::InvalidReply { .. }) => {}
            other => panic!("{raw:?} should be InvalidReply, got {other:?}"),
        }
    }
}

#[test]
fn hidden_destructive_statement_is_flagged() {
    let step = PlanStep::new(
        0,
        "Tidy".to_string(),
        "SELECT 1; DELETE FROM users".to_string(),
        None,
    );
    assert_eq!(step.access, StepAccess::Write);
    assert!(step.destructive_reason.is_some());
}

#[test]
fn where_on_its_own_line_is_not_reported_as_missing() {
    let step = PlanStep::new(
        0,
        "Re-point orders".to_string(),
        "UPDATE orders o\nSET customer_id = 17\nWHERE o.customer_id = 42".to_string(),
        None,
    );
    assert_eq!(step.access, StepAccess::Write);
    assert!(step.destructive_reason.is_none());
}

#[test]
fn parses_summary_reply() {
    let s = parse_summary_reply(
        "```json\n{\"answer\": \"42 users signed up.\", \"follow_ups\": [\"By country?\", \"\"]}\n```",
    )
    .unwrap();
    assert_eq!(s.answer, "42 users signed up.");
    assert_eq!(s.follow_ups, vec!["By country?".to_string()]);
    assert!(matches!(
        parse_summary_reply("{\"follow_ups\": []}"),
        Err(AgentError::InvalidReply { .. })
    ));
    assert!(matches!(
        parse_summary_reply("{\"answer\": \"  \"}"),
        Err(AgentError::InvalidReply { .. })
    ));
}

fn step(access_sql: &str) -> PlanStep {
    PlanStep::new(0, "t".to_string(), access_sql.to_string(), None)
}

#[test]
fn effective_mode_forces_plan_on_production() {
    assert_eq!(
        effective_mode(AgentMode::Act, Environment::Production),
        AgentMode::Plan
    );
    assert_eq!(
        effective_mode(AgentMode::Plan, Environment::Production),
        AgentMode::Plan
    );
    for env in [Environment::Local, Environment::Dev, Environment::Staging] {
        assert_eq!(effective_mode(AgentMode::Act, env), AgentMode::Act);
        assert_eq!(effective_mode(AgentMode::Plan, env), AgentMode::Plan);
    }
}

#[test]
fn policy_matrix() {
    let read = step("SELECT * FROM users LIMIT 200");
    let write = step("UPDATE users SET active = true WHERE id = 1");
    assert_eq!(read.access, StepAccess::Read);
    assert_eq!(write.access, StepAccess::Write);

    let envs = [
        Environment::Local,
        Environment::Dev,
        Environment::Staging,
        Environment::Production,
    ];
    for env in envs {
        for readonly in [false, true] {
            for mode in [AgentMode::Plan, AgentMode::Act] {
                let ctx = format!("{env:?} readonly={readonly} mode={mode:?}");

                // Reads: auto-run only in Act mode outside production.
                let expected_read = if mode == AgentMode::Act && !env.is_production() {
                    StepPolicy::AutoRun
                } else {
                    StepPolicy::NeedsApproval
                };
                assert_eq!(
                    step_policy(&read, mode, env, readonly),
                    expected_read,
                    "read: {ctx}"
                );

                // Writes: never auto-run; blocked on production or read-only profiles.
                let got = step_policy(&write, mode, env, readonly);
                if env.is_production() || readonly {
                    match got {
                        StepPolicy::Blocked { reason } => {
                            assert!(!reason.is_empty(), "write: {ctx}");
                            if env.is_production() {
                                assert!(reason.contains("production"), "write: {ctx}");
                            } else {
                                assert!(reason.contains("read-only"), "write: {ctx}");
                            }
                        }
                        other => panic!("write should be blocked ({ctx}), got {other:?}"),
                    }
                } else {
                    assert_eq!(got, StepPolicy::NeedsApproval, "write: {ctx}");
                }
            }
        }
    }
}
