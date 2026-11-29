//! Built-in skills: spec conformance, selection, per-harness injection, and no secrets.

use std::path::Path;

use ds_agent::{
    AgentInvocation, ColumnContext, ConversationTurn, SchemaContext, SkillBundle, SkillChannel,
    SkillRequest, SkillTask, StepResultForSummary, TableContext, TurnRole, build_editor_fix_prompt,
    build_fix_prompt, build_plan_prompt, build_summary_prompt, builtin_skill_folders, catalogue,
    invocation_with_model, invocation_with_skills, is_valid_skill_name, select_skills,
    skill_channel,
};
use ds_domain::{AgentKind, EngineKind, Environment};

fn schema(engine: EngineKind, environment: Environment, readonly: bool) -> SchemaContext {
    let col = |name: &str, ty: &str, pk: bool| ColumnContext {
        name: name.to_string(),
        data_type: ty.to_string(),
        nullable: !pk,
        is_primary_key: pk,
    };
    SchemaContext {
        profile_name: "Billing".to_string(),
        engine,
        environment,
        readonly,
        tables: vec![TableContext {
            namespace: "public".to_string(),
            name: "customers".to_string(),
            kind: "table".to_string(),
            approx_rows: Some(42_000),
            columns: vec![
                col("id", "bigint", true),
                col("email", "text", false),
                col("created_at", "timestamptz", false),
            ],
        }],
    }
}

fn names(bundle: &SkillBundle) -> Vec<&'static str> {
    bundle.names().to_vec()
}

// ---------------------------------------------------------------------------------------------
// Catalogue and spec conformance
// ---------------------------------------------------------------------------------------------

#[test]
fn catalogue_matches_the_skill_folders_on_disk() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("skills");
    let mut on_disk: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.path().join("SKILL.md").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    on_disk.sort();
    let mut embedded: Vec<String> = builtin_skill_folders().map(str::to_string).collect();
    embedded.sort();
    assert_eq!(
        on_disk, embedded,
        "every skill folder is embedded, and only those"
    );
    assert_eq!(catalogue().len(), 13);
}

#[test]
fn every_skill_follows_the_agent_skills_spec_and_house_rules() {
    let mut seen = std::collections::HashSet::new();
    for skill in catalogue() {
        assert!(is_valid_skill_name(&skill.name), "{}", skill.name);
        assert!(seen.insert(skill.name.clone()), "duplicate {}", skill.name);
        let description = skill.description.chars().count();
        assert!((1..=1024).contains(&description), "{}", skill.name);
        assert!(!skill.body.is_empty());
        // Zero-tool runs: no harness-specific shell expansion, file references, or scripts.
        for banned in ["!`", "${", "scripts/", "references/", "\u{2014}"] {
            assert!(
                !skill.body.contains(banned) && !skill.description.contains(banned),
                "{} contains {banned:?}",
                skill.name
            );
        }
        // Rendered skills sit inside `<skill>` tags; a body must not be able to close them.
        assert!(!skill.body.contains("</skill"), "{}", skill.name);
    }
}

#[test]
fn skill_files_have_spec_frontmatter_only() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("skills");
    for folder in builtin_skill_folders() {
        let text = std::fs::read_to_string(dir.join(folder).join("SKILL.md")).unwrap();
        let front = text
            .strip_prefix("---\n")
            .and_then(|r| r.split_once("\n---\n"))
            .map(|(f, _)| f)
            .unwrap();
        for line in front.lines().filter(|l| !l.starts_with(' ')) {
            let key = line.split_once(':').unwrap().0;
            assert!(
                ["name", "description", "license", "metadata"].contains(&key),
                "{folder}: {key}"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Selection
// ---------------------------------------------------------------------------------------------

#[test]
fn plan_on_a_writable_connection_gets_core_dialect_exploration_and_safe_writes() {
    let bundle = SkillBundle::for_plan(
        "How many customers signed up last week?",
        &schema(EngineKind::Postgres, Environment::Dev, false),
    );
    assert_eq!(
        names(&bundle),
        [
            "tablex-trust-boundary",
            "sql-postgresql",
            "read-only-exploration",
            "safe-writes"
        ]
    );
}

#[test]
fn production_and_read_only_get_the_guard_instead_of_safe_writes() {
    for (env, readonly) in [(Environment::Production, false), (Environment::Dev, true)] {
        let bundle = SkillBundle::for_plan(
            "Delete the test customers",
            &schema(EngineKind::Mysql, env, readonly),
        );
        let got = names(&bundle);
        assert!(got.contains(&"read-only-connection"), "{env:?} {readonly}");
        assert!(!got.contains(&"safe-writes"), "{env:?} {readonly}");
        assert!(got.contains(&"sql-mysql"));
    }
}

#[test]
fn each_engine_gets_exactly_its_own_dialect() {
    for (engine, dialect) in [
        (EngineKind::Postgres, "sql-postgresql"),
        (EngineKind::Mysql, "sql-mysql"),
        (EngineKind::MariaDb, "sql-mariadb"),
        (EngineKind::Sqlite, "sql-sqlite"),
    ] {
        let got = names(&SkillBundle::for_plan(
            "count rows",
            &schema(engine, Environment::Dev, false),
        ));
        let dialects: Vec<_> = got.iter().filter(|n| n.starts_with("sql-")).collect();
        assert_eq!(dialects, [&dialect], "{engine:?}");
    }
}

#[test]
fn trigger_skills_follow_english_and_vietnamese_questions() {
    let ctx = schema(EngineKind::Postgres, Environment::Staging, false);
    let cases = [
        ("Why is this report query so slow?", "index-advice"),
        ("Tối ưu truy vấn đơn hàng giúp tôi", "index-advice"),
        ("Find duplicate customers by email", "data-quality-checks"),
        ("Tìm khách hàng bị trùng email", "data-quality-checks"),
        ("Explain the schema for billing", "schema-explanation"),
        ("Giải thích quan hệ giữa các bảng", "schema-explanation"),
    ];
    for (question, skill) in cases {
        assert!(
            names(&SkillBundle::for_plan(question, &ctx)).contains(&skill),
            "{question} -> {skill}"
        );
    }
    let plain = names(&SkillBundle::for_plan("Total revenue by month", &ctx));
    for skill in ["index-advice", "data-quality-checks", "schema-explanation"] {
        assert!(!plain.contains(&skill), "{skill} without a trigger");
    }
}

#[test]
fn fix_summary_and_unknown_engine_selections() {
    let ctx = schema(EngineKind::Sqlite, Environment::Dev, false);
    assert_eq!(
        names(&SkillBundle::for_fix(&ctx)),
        ["tablex-trust-boundary", "sql-sqlite", "query-fix-sqlstate"]
    );
    assert_eq!(
        names(&SkillBundle::for_editor_fix(&ctx)),
        ["tablex-trust-boundary", "sql-sqlite", "query-fix-sqlstate"]
    );
    let prod = schema(EngineKind::Sqlite, Environment::Production, false);
    assert!(names(&SkillBundle::for_fix(&prod)).contains(&"read-only-connection"));
    assert_eq!(
        names(&SkillBundle::for_summary()),
        ["tablex-trust-boundary", "result-summary-privacy"]
    );
    // Without an engine, no dialect skill is guessed.
    let none = select_skills(&SkillRequest {
        task: SkillTask::Plan,
        engine: None,
        writes_blocked: true,
        question: "",
    });
    assert!(none.iter().all(|s| !s.name.starts_with("sql-")));
}

#[test]
fn rendered_bundle_wraps_each_skill_once() {
    let bundle = SkillBundle::for_summary();
    let text = bundle.text();
    assert!(text.starts_with("<skills>\n"));
    assert!(text.ends_with("</skills>"));
    for name in bundle.names() {
        assert_eq!(text.matches(&format!("<skill name=\"{name}\">")).count(), 1);
    }
    assert_eq!(text.matches("</skill>").count(), bundle.names().len());
    assert!(SkillBundle::default().is_empty());
    assert!(SkillBundle::default().text().is_empty());
}

// ---------------------------------------------------------------------------------------------
// Per-harness injection
// ---------------------------------------------------------------------------------------------

const PROMPT: &str = "PROMPT-BODY";

/// Every argument and stdin joined, with Codex's TOML-encoded developer instructions decoded.
fn all_text(inv: &AgentInvocation) -> String {
    let args: Vec<String> = inv
        .args
        .iter()
        .map(|a| match a.strip_prefix("developer_instructions=") {
            Some(v) => serde_json::from_str::<String>(v).expect("TOML basic string"),
            None => a.clone(),
        })
        .collect();
    let mut all = args.join("\u{1}");
    all.push('\u{1}');
    all.push_str(inv.stdin.as_deref().unwrap_or(""));
    for (key, value) in &inv.env {
        all.push('\u{1}');
        all.push_str(&format!("{key}={value}"));
    }
    for (path, contents) in &inv.support_files {
        all.push('\u{1}');
        all.push_str(&format!("{}={contents}", path.display()));
    }
    all
}

#[test]
fn channels_are_fixed_per_harness() {
    assert_eq!(
        skill_channel(AgentKind::ClaudeCode),
        SkillChannel::AppendSystemPrompt
    );
    assert_eq!(
        skill_channel(AgentKind::CodexCli),
        SkillChannel::DeveloperInstructions
    );
    for kind in [
        AgentKind::OpenCode,
        AgentKind::GeminiCli,
        AgentKind::Pi,
        AgentKind::Goose,
    ] {
        assert_eq!(
            skill_channel(kind),
            SkillChannel::PromptPreamble,
            "{kind:?}"
        );
    }
}

#[test]
fn each_harness_receives_the_skills_exactly_once_on_its_channel() {
    let sandbox = Path::new("/tmp/sbx");
    let bin = Path::new("/bin/agent");
    let bundle = SkillBundle::for_plan(
        "How many customers?",
        &schema(EngineKind::MariaDb, Environment::Dev, false),
    );
    let skills = bundle.text();
    for kind in AgentKind::ALL {
        let plain = invocation_with_model(kind, bin, PROMPT, sandbox, Some("m1"));
        let inv = invocation_with_skills(kind, bin, PROMPT, sandbox, Some("m1"), &bundle);
        let marker = "<skill name=\"sql-mariadb\">";
        assert_eq!(all_text(&inv).matches(marker).count(), 1, "{kind:?}");
        assert_eq!(all_text(&inv).matches(PROMPT).count(), 1, "{kind:?}");
        // Every flag of the verified launch is still present, in order.
        let mut rest = inv.args.iter();
        for arg in &plain.args {
            if arg == PROMPT {
                continue;
            }
            assert!(rest.any(|a| a == arg), "{kind:?} lost {arg:?}");
        }
        assert_eq!(inv.env, plain.env, "{kind:?}");
        assert_eq!(inv.output_file, plain.output_file, "{kind:?}");

        match skill_channel(kind) {
            SkillChannel::AppendSystemPrompt => {
                let at = inv
                    .args
                    .iter()
                    .position(|a| a == "--append-system-prompt")
                    .unwrap();
                assert_eq!(inv.args[at + 1], skills, "{kind:?}");
                assert_eq!(inv.stdin.as_deref(), Some(PROMPT), "{kind:?}");
                if let Some(sep) = inv.args.iter().position(|a| a == "--") {
                    assert!(at < sep, "options before the Pi separator");
                }
            }
            SkillChannel::DeveloperInstructions => {
                let at = inv
                    .args
                    .iter()
                    .position(|a| a.starts_with("developer_instructions="))
                    .unwrap();
                assert_eq!(inv.args[at - 1], "-c", "{kind:?}");
                let value = inv.args[at]
                    .strip_prefix("developer_instructions=")
                    .unwrap();
                let decoded: String = serde_json::from_str(value).unwrap();
                assert_eq!(decoded, skills);
                assert!(!value.contains('\n'), "one TOML line");
                assert_eq!(inv.args.last().map(String::as_str), Some("-"));
                assert_eq!(inv.stdin.as_deref(), Some(PROMPT));
            }
            SkillChannel::PromptPreamble => {
                let expected = format!("{skills}\n\n{PROMPT}");
                let carried = match kind {
                    AgentKind::OpenCode => inv.args.last().cloned(),
                    _ => inv.stdin.clone(),
                };
                assert_eq!(carried.as_deref(), Some(expected.as_str()), "{kind:?}");
                assert!(!inv.args.iter().any(|a| a == "--append-system-prompt"));
            }
        }
    }
}

#[test]
fn an_empty_bundle_keeps_the_verified_launch() {
    let sandbox = Path::new("/tmp/sbx");
    let bin = Path::new("/bin/agent");
    for kind in AgentKind::ALL {
        assert_eq!(
            invocation_with_skills(kind, bin, PROMPT, sandbox, None, &SkillBundle::default()),
            invocation_with_model(kind, bin, PROMPT, sandbox, None),
            "{kind:?}"
        );
    }
}

#[test]
fn debug_output_never_contains_skill_text() {
    let bundle = SkillBundle::for_summary();
    let debug = format!("{bundle:?}");
    assert!(debug.contains("result-summary-privacy"));
    assert!(!debug.contains("Private result summaries"));
    let inv = invocation_with_skills(
        AgentKind::ClaudeCode,
        Path::new("/bin/claude"),
        PROMPT,
        Path::new("/tmp"),
        None,
        &bundle,
    );
    assert!(!format!("{inv:?}").contains("Private result summaries"));
}

// ---------------------------------------------------------------------------------------------
// No secrets in skills, prompts, or launches
// ---------------------------------------------------------------------------------------------

/// Patterns that must never reach an agent: DSNs with credentials, keys, tokens, and PEM blocks.
fn assert_no_secrets(label: &str, text: &str) {
    assert_eq!(
        ds_diagnostics::redact(text),
        text,
        "{label}: redaction would change it, so it carries a secret-shaped value"
    );
    let dsn = regex::Regex::new(r"[a-zA-Z][a-zA-Z0-9+.-]*://[^\s/@]+@").unwrap();
    assert!(!dsn.is_match(text), "{label}: DSN with user info");
    for needle in [
        "BEGIN PRIVATE KEY",
        "sslpassword",
        "AWS_SECRET",
        "SUPER-SECRET-PW",
    ] {
        assert!(!text.contains(needle), "{label}: {needle}");
    }
}

#[test]
fn skills_prompts_and_launches_carry_no_secrets() {
    for skill in catalogue() {
        assert_no_secrets(&skill.name, &skill.body);
        assert_no_secrets(&skill.name, &skill.description);
    }

    let sandbox = Path::new("/tmp/sbx");
    let bin = Path::new("/bin/agent");
    let history = [ConversationTurn {
        role: TurnRole::User,
        text: "earlier question".to_string(),
    }];
    let results = [StepResultForSummary {
        title: "Count".to_string(),
        sql: "SELECT count(*) FROM customers".to_string(),
        columns: vec!["count".to_string()],
        rows: vec![vec!["42".to_string()]],
        total_rows: 1,
    }];
    for engine in [
        EngineKind::Postgres,
        EngineKind::Mysql,
        EngineKind::MariaDb,
        EngineKind::Sqlite,
    ] {
        for (env, readonly) in [
            (Environment::Dev, false),
            (Environment::Production, false),
            (Environment::Staging, true),
        ] {
            let ctx = schema(engine, env, readonly);
            let requests = [
                (
                    build_plan_prompt("How many customers?", &ctx, &history),
                    SkillBundle::for_plan("How many customers? index duplicates schema", &ctx),
                ),
                (
                    build_fix_prompt("SELECT x FROM customers", "column x missing", &ctx),
                    SkillBundle::for_fix(&ctx),
                ),
                (
                    build_editor_fix_prompt("SELECT x FROM customers", "syntax", &ctx),
                    SkillBundle::for_editor_fix(&ctx),
                ),
                (
                    build_summary_prompt("How many customers?", &results),
                    SkillBundle::for_summary(),
                ),
            ];
            for (prompt, bundle) in &requests {
                for kind in AgentKind::ALL {
                    let inv = invocation_with_skills(kind, bin, prompt, sandbox, None, bundle);
                    let label = format!("{kind:?} {engine:?} {env:?}");
                    assert_no_secrets(&label, &all_text(&inv));
                    for (key, value) in &inv.env {
                        assert!(
                            [
                                "CLAUDE_CODE_SAFE_MODE",
                                "OPENCODE_CONFIG_CONTENT",
                                "OPENCODE_DISABLE_PROJECT_CONFIG",
                                "OPENCODE_DISABLE_CLAUDE_CODE",
                                "OPENCODE_DISABLE_AUTOUPDATE",
                                "GOOSE_MODE",
                                "GOOSE_DISABLE_SESSION_NAMING",
                            ]
                            .contains(key),
                            "{label}: unexpected env {key}={value}"
                        );
                    }
                }
            }
        }
    }
}
