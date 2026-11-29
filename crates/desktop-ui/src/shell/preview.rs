//! Offscreen visual previews for design review (development only, feature `preview`).
//!
//! Renders the real shell with GPUI's headless Metal renderer in fixed scenarios and writes
//! one PNG per scenario. The scenarios use clearly fictitious sample data (an "Acme" orders
//! database) injected into the view model; nothing here is reachable from the shipped app,
//! and the feature is never enabled for release builds.

use super::StudioShell;
use crate::state::{
    AgentThread, AppRoute, EditorFixState, RowEstimate, StepRun, StepStatus, ThreadTurn,
    TurnStatus, WriteOutcome,
};
use ds_agent::{AgentPlan, DetectedAgent, PlanStep, SignInState, StepPolicy};
use ds_design_system::StudioAssets;
use ds_domain::{
    AgentKind, AgentMode, ColumnMeta, ConnectionProfile, EngineKind, Environment, HelperStatus,
    NamespaceMeta, QueryHistoryEntry, QueryMetrics, QueryStatus, Row, SchemaObject,
    SchemaObjectKind, ThemeMode, TypedValue,
};
use ds_engine::{AppServices, QueryExecutionResult, query::QueryResultSet};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, HeadlessAppContext, Window, WindowBounds, WindowOptions, px, size,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::runtime::Handle as TokioHandle;
use uuid::Uuid;

type Setup = fn(&mut StudioShell, &mut Window, &mut gpui_kit::Context<StudioShell>);

struct Scenario {
    name: &'static str,
    dark: bool,
    width: f32,
    height: f32,
    setup: Setup,
}

/// Renders every scenario into `out_dir` and returns the written files.
pub fn capture_previews(
    services: Arc<AppServices>,
    tokio: TokioHandle,
    out_dir: &Path,
) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(StudioAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        ds_design_system::fonts::register_fonts(cx);
    });

    let mut written = Vec::new();
    for sc in scenarios() {
        let services = services.clone();
        let tokio = tokio.clone();
        let (handle, view) = cx
            .update(|cx| {
                gpui_kit::open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds {
                            origin: Default::default(),
                            size: size(px(sc.width), px(sc.height)),
                        })),
                        focus: false,
                        show: false,
                        ..Default::default()
                    },
                    cx,
                    |window, cx| cx.new(|cx| StudioShell::new(services, tokio, window, cx)),
                )
            })
            .map_err(|e| format!("{}: {e}", sc.name))?;
        let dark = sc.dark;
        let setup = sc.setup;
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |shell, cx| {
                shell.preview_reset(dark, window, cx);
                setup(shell, window, cx);
            });
            window.render_frame(cx);
            window.render_frame(cx);
        })
        .map_err(|e| format!("{}: {e}", sc.name))?;
        let image = cx
            .capture_screenshot(handle)
            .map_err(|e| format!("{}: {e}", sc.name))?;
        let path = out_dir.join(format!("{}.png", sc.name));
        image.save(&path).map_err(|e| format!("{}: {e}", sc.name))?;
        written.push(path);
        let _ = cx.update_window(handle, |_, window, _| window.remove_window());
    }
    Ok(written)
}

fn scenarios() -> Vec<Scenario> {
    let mut out = Vec::new();
    let base: [(&'static str, Setup); 31] = [
        ("01-ask-first-run", |s, w, cx| s.preview_first_run(w, cx)),
        ("02-ask-home", |s, w, cx| s.preview_home(w, cx)),
        ("03-ask-agent-picker", |s, w, cx| {
            s.preview_home(w, cx);
            s.vm.ask.show_agent_picker = true;
        }),
        ("04-thread-plan", |s, w, cx| s.preview_thread(w, cx)),
        ("05-thread-planning", |s, w, cx| {
            s.preview_thread(w, cx);
            s.preview_push_turn(TurnStatus::Planning, Some(7));
        }),
        ("06-review-change", |s, w, cx| {
            s.preview_update_review(w, cx)
        }),
        ("07-thread-production", |s, w, cx| {
            s.preview_production(w, cx)
        }),
        ("08-search-or-ask", |s, w, cx| {
            s.preview_home(w, cx);
            s.preview_drafts();
            s.vm.show_command_palette = true;
            s.palette_input
                .update(cx, |i, cx| i.set_value("revenue by region", w, cx));
        }),
        ("09-data-and-sql", |s, w, cx| {
            s.preview_home(w, cx);
            s.vm.route = Some(AppRoute::Workspace);
        }),
        ("10-connections", |s, w, cx| {
            s.preview_home(w, cx);
            s.vm.route = Some(AppRoute::CloudAccounts);
        }),
        ("11-activity", |s, w, cx| {
            s.preview_home(w, cx);
            s.vm.route = Some(AppRoute::QueryHistory);
        }),
        ("12-settings", |s, w, cx| {
            s.preview_home(w, cx);
            s.vm.route = Some(AppRoute::Settings);
        }),
        ("13-new-connection", |s, w, cx| {
            s.preview_home(w, cx);
            s.open_connection_wizard(None, w, cx);
        }),
        ("14-thread-agent-error", |s, w, cx| {
            s.preview_thread(w, cx);
            s.preview_push_turn(
                TurnStatus::Failed {
                    message: "claude exited with status 1 after 2.4 s\nInvalid API key · Please run /login"
                        .to_string(),
                    remediation: Some(
                        "run `claude` in Terminal and sign in, then try again.".to_string(),
                    ),
                },
                Some(7),
            );
        }),
        ("15-thread-stopped", |s, w, cx| {
            s.preview_thread(w, cx);
            s.preview_push_turn(TurnStatus::Stopped, Some(7));
        }),
        ("16-review-destructive", |s, w, cx| {
            s.preview_destructive_review(w, cx);
            s.preview_type_confirmation("custo", w, cx);
        }),
        ("17-review-destructive-confirmed", |s, w, cx| {
            s.preview_destructive_review(w, cx);
            s.preview_type_confirmation("customers", w, cx);
        }),
        ("27-editor-fix", |s, w, cx| s.preview_editor_fix(w, cx)),
        ("28-palette-tables-and-sql", |s, w, cx| {
            s.preview_thread(w, cx);
            s.preview_drafts();
            s.vm.show_command_palette = true;
            s.palette_input
                .update(cx, |i, cx| i.set_value("order", w, cx));
        }),
        ("29-editor-fix-asking", |s, w, cx| {
            s.preview_editor_fix(w, cx);
            if let Some(tab) = s.vm.active_tab_id {
                s.vm.ask.editor_fixes.insert(
                    tab,
                    EditorFixState::Asking {
                        agent: AgentKind::ClaudeCode,
                        cancel: ds_agent::AgentCancel::new(),
                    },
                );
            }
        }),
        ("71-thread-act-running", |s, w, cx| {
            s.preview_act_running(w, cx)
        }),
        ("72-thread-answered", |s, w, cx| s.preview_answered(w, cx)),
        ("73-thread-write-review", |s, w, cx| {
            s.preview_merge_thread(AgentMode::Plan, w, cx);
        }),
        ("74-review-running", |s, w, cx| {
            s.preview_update_review(w, cx);
            s.preview_set_step(StepStatus::Running);
        }),
        ("75-review-failed", |s, w, cx| {
            s.preview_update_review(w, cx);
            let outcome = WriteOutcome::RolledBack {
                error: "ERROR: relation \"customer_dupes\" does not exist (SQLSTATE 42P01)"
                    .to_string(),
            };
            s.preview_set_step(StepStatus::Failed(outcome.summary("orders")));
            let (turn, step) = s.preview_review_key();
            s.vm.ask.write_outcomes.insert((turn, step), outcome);
        }),
        ("76-review-blocked-production", |s, w, cx| {
            s.preview_production(w, cx);
            let thread = &s.vm.ask.threads[1];
            let (th, tu) = (thread.id, thread.turns[0].id);
            s.open_review(th, tu, 1, w, cx);
            if let Some(r) = s.vm.ask.review.as_mut() {
                r.estimate = RowEstimate::Rows(3);
            }
        }),
        ("77-palette-empty", |s, w, cx| {
            s.preview_home(w, cx);
            s.preview_drafts();
            s.vm.show_command_palette = true;
        }),
        ("78-editor-results", |s, w, cx| {
            s.preview_editor_results(w, cx)
        }),
        ("79-editor-destructive", |s, w, cx| {
            s.preview_editor_destructive(w, cx)
        }),
        ("80-editor-running", |s, w, cx| {
            s.preview_editor_running(w, cx)
        }),
        ("81-home-production", |s, w, cx| {
            s.preview_home(w, cx);
            s.preview_select_production();
        }),
    ];
    for (name, setup) in base {
        out.push(Scenario {
            name,
            dark: false,
            width: 1320.0,
            height: 840.0,
            setup,
        });
    }
    let dark: [(&'static str, Setup); 12] = [
        ("21-dark-ask-home", |s, w, cx| s.preview_home(w, cx)),
        ("22-dark-thread-plan", |s, w, cx| s.preview_thread(w, cx)),
        ("23-dark-review-change", |s, w, cx| {
            s.preview_update_review(w, cx);
        }),
        ("24-dark-production", |s, w, cx| s.preview_production(w, cx)),
        ("25-dark-settings", |s, w, cx| {
            s.preview_home(w, cx);
            s.vm.route = Some(AppRoute::Settings);
        }),
        ("26-dark-connections", |s, w, cx| {
            s.preview_home(w, cx);
            s.vm.route = Some(AppRoute::CloudAccounts);
        }),
        ("35-dark-thread-planning", |s, w, cx| {
            s.preview_thread(w, cx);
            s.preview_push_turn(TurnStatus::Planning, Some(7));
        }),
        ("82-dark-thread-answered", |s, w, cx| {
            s.preview_answered(w, cx)
        }),
        ("83-dark-review-destructive", |s, w, cx| {
            s.preview_destructive_review(w, cx);
            s.preview_type_confirmation("custo", w, cx);
        }),
        ("84-dark-palette", |s, w, cx| {
            s.preview_home(w, cx);
            s.preview_drafts();
            s.vm.show_command_palette = true;
            s.palette_input
                .update(cx, |i, cx| i.set_value("revenue by region", w, cx));
        }),
        ("85-dark-editor-fix", |s, w, cx| s.preview_editor_fix(w, cx)),
        ("86-dark-agent-picker", |s, w, cx| {
            s.preview_home(w, cx);
            s.vm.ask.show_agent_picker = true;
        }),
    ];
    for (name, setup) in dark {
        out.push(Scenario {
            name,
            dark: true,
            width: 1320.0,
            height: 840.0,
            setup,
        });
    }
    out.push(Scenario {
        name: "31-narrow-thread",
        dark: false,
        width: 900.0,
        height: 600.0,
        setup: |s, w, cx| s.preview_thread(w, cx),
    });
    // Minimum window width with a long production connection name: the name ellipsises, the
    // production pill stays whole, and the send button stays inside the composer.
    out.push(Scenario {
        name: "32-narrow-production-long-name",
        dark: false,
        width: 900.0,
        height: 600.0,
        setup: |s, w, cx| {
            s.preview_home(w, cx);
            s.preview_select_production();
            s.vm.profiles[1].name = "analytics-replica-eu-west-1-billing".to_string();
        },
    });
    for (name, dark, width, height, setup) in super::preview_data::scenarios() {
        out.push(Scenario {
            name,
            dark,
            width,
            height,
            setup,
        });
    }
    out
}

fn sample_profiles() -> Vec<ConnectionProfile> {
    let mut orders = ConnectionProfile::new_network(
        "orders-db",
        EngineKind::Postgres,
        "db.staging.example.com",
        5432,
        "orders",
        "analyst",
        Environment::Staging,
    );
    orders.transport.hops = vec![ds_domain::TransportHop::Ssh {
        host: "bastion.example.com".to_string(),
        port: 22,
        username: "deploy".to_string(),
        identity_file: None,
        use_agent: true,
        passphrase_secret_ref: None,
        password_secret_ref: None,
    }];
    let mut prod = ConnectionProfile::new_network(
        "billing-prod",
        EngineKind::Postgres,
        "billing.example.com",
        5432,
        "billing",
        "readonly",
        Environment::Production,
    );
    prod.readonly = true;
    let local = ConnectionProfile::new_sqlite("local.sqlite", PathBuf::from("/tmp/acme.sqlite3"));
    vec![orders, prod, local]
}

fn sample_agents() -> Vec<DetectedAgent> {
    vec![
        DetectedAgent {
            kind: AgentKind::ClaudeCode,
            path: Some(PathBuf::from("/opt/homebrew/bin/claude")),
            version: Some("2.1.296".to_string()),
            sign_in: SignInState::Ready,
        },
        DetectedAgent {
            kind: AgentKind::CodexCli,
            path: Some(PathBuf::from("/opt/homebrew/bin/codex")),
            version: Some("0.167.0".to_string()),
            sign_in: SignInState::Ready,
        },
        DetectedAgent {
            kind: AgentKind::OpenCode,
            path: Some(PathBuf::from("/usr/local/bin/opencode")),
            version: Some("2.4.1".to_string()),
            sign_in: SignInState::Ready,
        },
        DetectedAgent {
            kind: AgentKind::GeminiCli,
            path: Some(PathBuf::from("/opt/homebrew/bin/gemini")),
            version: None,
            sign_in: SignInState::NotSignedIn,
        },
        DetectedAgent {
            kind: AgentKind::Pi,
            path: Some(PathBuf::from("/Users/me/.local/bin/pi")),
            version: Some("1.5.0".to_string()),
            sign_in: SignInState::Ready,
        },
        DetectedAgent {
            kind: AgentKind::Goose,
            path: None,
            version: None,
            sign_in: SignInState::Ready,
        },
    ]
}

fn table(name: &str, rows: i64) -> SchemaObject {
    SchemaObject {
        namespace: "public".to_string(),
        name: name.to_string(),
        kind: SchemaObjectKind::Table,
        approx_row_count: Some(rows),
    }
}

/// A finished query result for the fictitious Acme database.
fn sample_result(
    cols: &[(&str, &str)],
    rows: Vec<Vec<TypedValue>>,
    elapsed_ms: u64,
) -> QueryExecutionResult {
    let n = rows.len();
    QueryExecutionResult {
        job_id: Uuid::new_v4(),
        status: QueryStatus::Completed,
        result_sets: vec![QueryResultSet {
            columns: cols
                .iter()
                .map(|(name, ty)| ColumnMeta {
                    name: (*name).to_string(),
                    type_name: (*ty).to_string(),
                    nullable: Some(false),
                })
                .collect(),
            rows: rows.into_iter().map(|cells| Row { cells }).collect(),
            affected_rows: None,
        }],
        metrics: QueryMetrics {
            elapsed_ms,
            rows_received: n,
            affected_rows: None,
            preview_capped: false,
            warnings: Vec::new(),
        },
        error: None,
    }
}

fn txt(s: &str) -> TypedValue {
    TypedValue::Text(s.to_string())
}

fn revenue_result() -> QueryExecutionResult {
    let row = |r: &str, rev: &str, n: i64| vec![txt(r), txt(rev), TypedValue::Int(n)];
    sample_result(
        &[
            ("region", "text"),
            ("revenue", "numeric"),
            ("orders", "bigint"),
        ],
        vec![
            row("London", "48210.40", 312),
            row("Manchester", "31905.10", 220),
            row("Birmingham", "22480.00", 171),
            row("Leeds", "15032.75", 118),
            row("Glasgow", "12118.20", 96),
        ],
        42,
    )
}

fn comparison_result() -> QueryExecutionResult {
    let row = |r: &str, a: &str, b: &str| vec![txt(r), txt(a), txt(b)];
    sample_result(
        &[
            ("region", "text"),
            ("revenue", "numeric"),
            ("previous", "numeric"),
        ],
        vec![
            row("London", "48210.40", "44902.15"),
            row("Manchester", "31905.10", "29870.00"),
            row("Birmingham", "22480.00", "21960.35"),
            row("Leeds", "15032.75", "14108.90"),
            row("Glasgow", "12118.20", "11402.60"),
        ],
        57,
    )
}

fn duplicates_result() -> QueryExecutionResult {
    let row = |e: &str, k: i64, d: &str, o: i64| {
        vec![txt(e), TypedValue::Int(k), txt(d), TypedValue::Int(o)]
    };
    sample_result(
        &[
            ("email", "text"),
            ("keep_id", "bigint"),
            ("duplicate_ids", "bigint[]"),
            ("orders", "bigint"),
        ],
        vec![
            row("amy.p@example.co.uk", 1042, "{3381}", 7),
            row("j.osei@example.com", 2210, "{2214, 5120}", 12),
            row("r.khan@example.org", 877, "{4410}", 3),
            row("sam.lee@example.com", 3011, "{3012}", 1),
        ],
        61,
    )
}

const REVENUE_SQL: &str = "SELECT r.name AS region,\n       sum(o.total) AS revenue,\n       count(*) AS orders\nFROM orders o\nJOIN regions r ON r.id = o.region_id\nWHERE o.created_at >= now() - interval '30 days'\n  AND o.status <> 'refunded'\nGROUP BY r.name\nORDER BY revenue DESC;";
const COMPARE_SQL: &str = "SELECT r.name AS region,\n       sum(o.total) FILTER (WHERE o.created_at >= now() - interval '30 days') AS revenue,\n       sum(o.total) FILTER (WHERE o.created_at < now() - interval '30 days') AS previous\nFROM orders o\nJOIN regions r ON r.id = o.region_id\nWHERE o.created_at >= now() - interval '60 days'\n  AND o.status <> 'refunded'\nGROUP BY r.name;";
const MERGE_UPDATE_SQL: &str = "UPDATE orders o\nSET customer_id = d.keep_id\nFROM customer_dupes d\nWHERE o.customer_id = ANY (d.duplicate_ids);";
const MERGE_DELETE_SQL: &str =
    "DELETE FROM customers c\nUSING customer_dupes d\nWHERE c.id = ANY (d.duplicate_ids);";

/// A step and its run state: (title, sql, rationale, status).
type StepSpec = (&'static str, &'static str, &'static str, StepStatus);

/// A thread on `profile` with one turn built from `steps` under `mode`'s policy.
fn sample_thread(
    profile: &ConnectionProfile,
    mode: AgentMode,
    title: &str,
    question: &str,
    summary: &str,
    steps: Vec<StepSpec>,
) -> AgentThread {
    let env = profile.environment;
    let mode = ds_agent::effective_mode(mode, env);
    let plan_steps: Vec<PlanStep> = steps
        .iter()
        .enumerate()
        .map(|(i, (t, sql, why, _))| {
            PlanStep::new(
                i,
                (*t).to_string(),
                (*sql).to_string(),
                Some((*why).to_string()),
            )
        })
        .collect();
    let runs = plan_steps
        .iter()
        .zip(steps)
        .map(|(s, (_, _, _, status))| StepRun {
            policy: ds_agent::step_policy(s, mode, env, profile.readonly),
            status,
            show_sql: false,
        })
        .collect();
    AgentThread {
        id: Uuid::new_v4(),
        title: title.to_string(),
        profile_id: Some(profile.id),
        agent: AgentKind::ClaudeCode,
        model: Some("sonnet".to_string()),
        mode,
        created_at: chrono::Utc::now(),
        turns: vec![ThreadTurn {
            id: Uuid::new_v4(),
            question: question.to_string(),
            asked_at: chrono::Utc::now(),
            status: TurnStatus::Ready,
            plan: Some(AgentPlan {
                summary: summary.to_string(),
                answer: None,
                steps: plan_steps,
                follow_ups: Vec::new(),
            }),
            steps: runs,
            summary: None,
            summary_follow_ups: Vec::new(),
            planning_tables: Some(7),
        }],
    }
}

/// Sidebar-only thread: `review` waits on a write, `busy` is still planning.
fn side_thread(title: &str, review: bool, busy: bool) -> AgentThread {
    let step = PlanStep::new(
        0,
        "Step".to_string(),
        if review {
            MERGE_UPDATE_SQL.to_string()
        } else {
            "SELECT 1".to_string()
        },
        None,
    );
    AgentThread {
        id: Uuid::new_v4(),
        title: title.to_string(),
        profile_id: None,
        agent: AgentKind::ClaudeCode,
        model: None,
        mode: AgentMode::Plan,
        created_at: chrono::Utc::now(),
        turns: vec![ThreadTurn {
            id: Uuid::new_v4(),
            question: title.to_string(),
            asked_at: chrono::Utc::now(),
            status: if busy {
                TurnStatus::Planning
            } else {
                TurnStatus::Ready
            },
            plan: Some(AgentPlan {
                summary: String::new(),
                answer: None,
                steps: vec![step],
                follow_ups: Vec::new(),
            }),
            steps: vec![StepRun {
                policy: if review {
                    StepPolicy::NeedsApproval
                } else {
                    StepPolicy::AutoRun
                },
                status: if review {
                    StepStatus::Proposed
                } else {
                    StepStatus::Skipped
                },
                show_sql: false,
            }],
            summary: None,
            summary_follow_ups: Vec::new(),
            planning_tables: None,
        }],
    }
}

impl StudioShell {
    fn preview_reset(&mut self, dark: bool, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        self.vm.settings.theme = mode;
        ds_design_system::sync_gpui_component_theme(mode, window, cx);
        self.vm.profiles.clear();
        self.vm.selected_profile_id = None;
        self.vm.active_profile_ids.clear();
        self.vm.ask.agents = sample_agents();
        self.vm
            .settings
            .ai
            .agent_models
            .insert(AgentKind::ClaudeCode, "sonnet".to_string());
        self.vm.ask.detecting = false;
        self.vm.ask.selected_agent = Some(AgentKind::ClaudeCode);
        self.vm.ask.threads.clear();
        self.vm.ask.active_thread_id = None;
        self.vm.history.clear();
        self.vm.banner_info = None;
        self.vm.banner_error = None;
        self.vm.route = Some(AppRoute::Ask);
        self.vm.helpers = [
            "ssh",
            "aws",
            "session-manager-plugin",
            "gcloud",
            "cloud-sql-proxy",
            "az",
            "kubectl",
        ]
        .iter()
        .enumerate()
        .map(|(i, id)| HelperStatus {
            helper_id: (*id).to_string(),
            display_name: (*id).to_string(),
            installed: i != 4 && i != 6,
            path: (i != 4 && i != 6).then(|| PathBuf::from(format!("/opt/homebrew/bin/{id}"))),
            detected_version: (i != 4 && i != 6).then(|| "1.0.0".to_string()),
            verified: i != 4 && i != 6,
            notes: String::new(),
        })
        .collect();
    }

    fn preview_first_run(&mut self, _window: &mut Window, _cx: &mut gpui_kit::Context<Self>) {}

    fn preview_home(&mut self, _window: &mut Window, _cx: &mut gpui_kit::Context<Self>) {
        let profiles = sample_profiles();
        let orders = profiles[0].id;
        self.vm.profiles = profiles;
        self.vm.selected_profile_id = Some(orders);
        self.vm.active_profile_ids = vec![orders];
        self.vm.explorer.namespaces.insert(
            orders,
            vec![NamespaceMeta {
                name: "public".to_string(),
                is_system: false,
            }],
        );
        self.vm.explorer.objects.insert(
            (orders, "public".to_string()),
            vec![
                table("orders", 12_480),
                table("customers", 3_210),
                table("order_items", 41_902),
                table("regions", 12),
                table("invoices", 11_870),
                table("payments", 12_044),
                table("products", 486),
            ],
        );
        self.vm.ask.threads = vec![
            side_thread("Revenue by region, last 30 days", false, false),
            side_thread("Merge duplicate customers", true, false),
            side_thread("Why did sign-ups dip on 24/11?", false, true),
            side_thread("Explain the invoices schema", false, false),
            side_thread("Speed up invoices_by_month", false, false),
        ];
        let now = chrono::Utc::now();
        self.vm.history = vec![
            QueryHistoryEntry {
                id: Uuid::new_v4(),
                profile_id: orders,
                profile_name: "orders-db".to_string(),
                executed_at: now,
                duration_ms: 42,
                status: QueryStatus::Completed,
                rows_affected_or_returned: Some(5),
                statement_hash: "a1".to_string(),
                sql_text: Some("SELECT r.name AS region, count(*) AS orders FROM orders o JOIN regions r ON r.id = o.region_id GROUP BY r.name".to_string()),
                favourite: false,
                source: None,
                access: None,
            },
            QueryHistoryEntry {
                id: Uuid::new_v4(),
                profile_id: self.vm.profiles[1].id,
                profile_name: "billing-prod".to_string(),
                executed_at: now,
                duration_ms: 18,
                status: QueryStatus::Completed,
                rows_affected_or_returned: Some(1),
                statement_hash: "b2".to_string(),
                sql_text: None,
                favourite: false,
                source: None,
                access: None,
            },
            QueryHistoryEntry {
                id: Uuid::new_v4(),
                profile_id: orders,
                profile_name: "orders-db".to_string(),
                executed_at: now,
                duration_ms: 7,
                status: QueryStatus::Failed,
                rows_affected_or_returned: None,
                statement_hash: "c3".to_string(),
                sql_text: Some("SELECT total FROM invoices".to_string()),
                favourite: false,
                source: None,
                access: None,
            },
        ];
    }

    /// Replaces the first sidebar thread with `thread` and opens it.
    fn preview_open(&mut self, index: usize, thread: AgentThread) {
        self.vm.ask.active_thread_id = Some(thread.id);
        if index < self.vm.ask.threads.len() {
            self.vm.ask.threads[index] = thread;
        } else {
            self.vm.ask.threads.push(thread);
        }
    }

    fn preview_revenue_thread(
        &self,
        mode: AgentMode,
        steps: Vec<StepSpec>,
        summary: &str,
    ) -> AgentThread {
        sample_thread(
            &self.vm.profiles[0],
            mode,
            "Revenue by region, last 30 days",
            "What was revenue by region over the last 30 days, and how does it compare with the 30 days before?",
            summary,
            steps,
        )
    }

    /// Thread "Plan ready": two reads waiting for approval.
    fn preview_thread(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.preview_home(window, cx);
        let thread = self.preview_revenue_thread(
            AgentMode::Plan,
            vec![
                (
                    "Revenue by region, last 30 days",
                    REVENUE_SQL,
                    "Sums orders.total by region for the last 30 days.",
                    StepStatus::Proposed,
                ),
                (
                    "Compare with the previous 30 days",
                    COMPARE_SQL,
                    "Same totals, split into this window and the one before.",
                    StepStatus::Proposed,
                ),
            ],
            "Here is the plan: two reads on orders and regions. Refunded orders are left out. Nothing runs until you say so.",
        );
        self.preview_open(0, thread);
    }

    fn preview_act_running(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.preview_home(window, cx);
        self.vm.ask.mode = AgentMode::Act;
        let thread = self.preview_revenue_thread(
            AgentMode::Act,
            vec![
                (
                    "Revenue by region, last 30 days",
                    REVENUE_SQL,
                    "Sums orders.total by region for the last 30 days.",
                    StepStatus::Done(Box::new(revenue_result())),
                ),
                (
                    "Compare with the previous 30 days",
                    COMPARE_SQL,
                    "Same totals, split into this window and the one before.",
                    StepStatus::Running,
                ),
            ],
            "Two reads: this month by region, then the same window a month earlier. Refunded orders are left out.",
        );
        self.preview_open(0, thread);
    }

    fn preview_answered(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.preview_home(window, cx);
        let mut thread = self.preview_revenue_thread(
            AgentMode::Plan,
            vec![
                (
                    "Revenue by region, last 30 days",
                    REVENUE_SQL,
                    "Sums orders.total by region for the last 30 days.",
                    StepStatus::Done(Box::new(revenue_result())),
                ),
                (
                    "Compare with the previous 30 days",
                    COMPARE_SQL,
                    "Same totals, split into this window and the one before.",
                    StepStatus::Done(Box::new(comparison_result())),
                ),
            ],
            "Two reads: this month by region, then the same window a month earlier. Refunded orders are left out.",
        );
        if let Some(plan) = thread.turns[0].plan.as_mut() {
            plan.answer = Some("Revenue is up in every region, 6.6 % overall. London leads with £48,210 from 312 orders, and Birmingham grew least at 2.4 %.".to_string());
            plan.follow_ups = vec![
                "Break London down by week".to_string(),
                "Chart this".to_string(),
                "Which products drove Leeds?".to_string(),
            ];
        }
        self.preview_open(0, thread);
    }

    /// "Merge duplicate customers": a read with a result, then two writes to review.
    fn preview_merge_thread(
        &mut self,
        mode: AgentMode,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.preview_home(window, cx);
        self.vm.ask.mode = mode;
        let thread = sample_thread(
            &self.vm.profiles[0],
            mode,
            "Merge duplicate customers",
            "Merge customers that share an email. Keep the oldest record and move their orders to it.",
            "I found the duplicates with a read, then planned two writes. Writes always wait for your review, even in Act mode.",
            vec![
                (
                    "Find customers that share an email",
                    "SELECT lower(email) AS email, min(id) AS keep_id,\n       array_agg(id) FILTER (WHERE id <> min(id)) AS duplicate_ids,\n       count(o.id) AS orders\nFROM customers c LEFT JOIN orders o ON o.customer_id = c.id\nGROUP BY lower(email) HAVING count(*) > 1;",
                    "Groups customers by lower(email) and keeps the lowest id in each group.",
                    StepStatus::Done(Box::new(duplicates_result())),
                ),
                (
                    "Move orders to the kept customer",
                    MERGE_UPDATE_SQL,
                    "Re-points orders.customer_id from each duplicate to the kept id. Touches 23 orders.",
                    StepStatus::Proposed,
                ),
                (
                    "Delete the duplicate customer rows",
                    MERGE_DELETE_SQL,
                    "Removes 16 rows from customers once no order points at them.",
                    StepStatus::Proposed,
                ),
            ],
        );
        self.preview_open(1, thread);
    }

    fn preview_select_production(&mut self) {
        let prod = self.vm.profiles[1].id;
        self.vm.selected_profile_id = Some(prod);
        self.vm.active_profile_ids.push(prod);
        self.vm.explorer.objects.insert(
            (prod, "public".to_string()),
            vec![table("payments", 182_340), table("invoices", 96_120)],
        );
        self.vm.ask.threads = vec![
            side_thread("Failed payments this week", false, false),
            side_thread("Which invoices are overdue?", false, false),
            side_thread("Refund volume by card brand", false, false),
        ];
    }

    fn preview_production(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.preview_home(window, cx);
        self.preview_select_production();
        self.vm.ask.mode = AgentMode::Act;
        let thread = sample_thread(
            &self.vm.profiles[1],
            AgentMode::Act,
            "Which invoices are overdue?",
            "Which invoices are more than 30 days overdue? Void the three test ones from last week.",
            "billing-prod is production, so I am in Plan mode: the read waits for you, and the write is blocked.",
            vec![
                (
                    "List invoices overdue by more than 30 days",
                    "SELECT id, customer_id, total, due_on\nFROM invoices\nWHERE status = 'open'\n  AND due_on < current_date - 30\nORDER BY due_on;",
                    "Reads invoices with status open and a due date before 29/10/2026.",
                    StepStatus::Proposed,
                ),
                (
                    "Void the three test invoices",
                    "UPDATE invoices\nSET status = 'void'\nWHERE number IN ('INV-20931', 'INV-20932', 'INV-20940');",
                    "Sets status to void for INV-20931, INV-20932, and INV-20940.",
                    StepStatus::Proposed,
                ),
            ],
        );
        self.preview_open(1, thread);
    }
}

impl StudioShell {
    /// Replaces the active preview thread's turns with one turn in `status`.
    fn preview_push_turn(&mut self, status: TurnStatus, tables: Option<usize>) {
        let Some(id) = self.vm.ask.active_thread_id else {
            return;
        };
        if let Some(t) = self.vm.ask.threads.iter_mut().find(|t| t.id == id) {
            let mut turn = t.turns[0].clone();
            turn.id = Uuid::new_v4();
            turn.status = status;
            turn.plan = None;
            turn.steps.clear();
            turn.planning_tables = tables;
            // Show only the new turn so the state is visible without scrolling.
            t.turns = vec![turn];
        }
    }

    /// The merge thread with the review dialog open on step `step`.
    fn preview_merge_review(
        &mut self,
        step: usize,
        rows: u64,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.preview_merge_thread(AgentMode::Act, window, cx);
        let thread = &self.vm.ask.threads[1];
        let (th, tu) = (thread.id, thread.turns[0].id);
        self.open_review(th, tu, step, window, cx);
        // Sample planner estimate for the fictitious Acme database.
        if let Some(r) = self.vm.ask.review.as_mut() {
            r.estimate = RowEstimate::Rows(rows);
        }
    }

    fn preview_update_review(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.preview_merge_review(1, 23, window, cx);
    }

    fn preview_destructive_review(
        &mut self,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.preview_merge_review(2, 16, window, cx);
    }

    fn preview_type_confirmation(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        if let Some(input) = self
            .vm
            .ask
            .review
            .as_ref()
            .and_then(|r| r.confirm_input.clone())
        {
            input.update(cx, |i, cx| i.set_value(text, window, cx));
        }
    }

    fn preview_review_key(&self) -> (Uuid, usize) {
        let r = self.vm.ask.review.as_ref().expect("review open");
        (r.turn_id, r.step)
    }

    fn preview_set_step(&mut self, status: StepStatus) {
        let (turn_id, step) = self.preview_review_key();
        for t in &mut self.vm.ask.threads {
            for x in t.turns.iter_mut().filter(|x| x.id == turn_id) {
                if let Some(run) = x.steps.get_mut(step) {
                    run.status = status.clone();
                }
            }
        }
    }

    /// SQL editor with a finished result.
    fn preview_editor_results(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.preview_home(window, cx);
        let pid = self.vm.profiles[0].id;
        self.open_new_sql_tab(pid, window, cx);
        let sql = "-- Revenue by region, last 30 days (paid GBP orders)\nSELECT\n  region,\n  count(*) AS orders,\n  sum(total) AS revenue\nFROM orders\nWHERE status = 'paid'\nGROUP BY region\nORDER BY revenue DESC;\n";
        self.sql_input
            .update(cx, |i, cx| i.set_value(sql, window, cx));
        let tab_id = self.vm.active_tab_id.expect("sql tab");
        if let Some(tab) = self.vm.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.title = "Revenue by region.sql".to_string();
            tab.sql_text = sql.to_string();
            tab.query_result = Some(revenue_result());
        }
    }

    /// A DELETE in the editor waiting for confirmation (the real check sets the reason).
    fn preview_editor_destructive(
        &mut self,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.preview_editor_results(window, cx);
        let sql = "-- Remove test orders created by the load script\nDELETE FROM public.orders\nWHERE created_by = 'load-test';\n";
        self.sql_input
            .update(cx, |i, cx| i.set_value(sql, window, cx));
        if let Some(tab) = self.active_tab_mut() {
            tab.sql_text = sql.to_string();
            tab.query_result = None;
        }
        self.execute_active_sql(false, false, cx);
    }

    fn preview_editor_running(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.preview_editor_results(window, cx);
        if let Some(tab) = self.active_tab_mut() {
            tab.query_result = None;
            tab.running_query = true;
        }
    }

    fn preview_drafts(&mut self) {
        let pid = self.vm.profiles[0].id;
        self.vm.palette_drafts = vec![ds_domain::WorkspaceTab {
            id: Uuid::new_v4(),
            profile_id: pid,
            title: "Revenue by region.sql".to_string(),
            kind: ds_domain::TabKind::Sql,
            namespace: None,
            object_name: None,
            sql_draft: "SELECT region, sum(total) AS revenue FROM orders GROUP BY region"
                .to_string(),
            dirty: false,
        }];
    }

    fn preview_editor_fix(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.preview_home(window, cx);
        let pid = self.vm.profiles[0].id;
        self.open_new_sql_tab(pid, window, cx);
        let original = "-- Revenue by region, last 30 days (paid GBP orders)\nSELECT\n  regoin,\n  count(*)               AS orders,\n  sum(total)             AS revenue,\n  round(avg(total), 2)   AS avg_order\nFROM orders\nWHERE status = 'paid'\n  AND currency = 'GBP'\n  AND created_at >= now() - interval '30 days'\nGROUP BY region\nORDER BY revenue DESC;\n\n-- Raw rows behind the totals\nSELECT id, customer_id, region, total, created_at\nFROM orders\nWHERE status = 'paid' AND created_at >= now() - interval '30 days';";
        let fixed = original.replace("  regoin,", "  region,");
        self.sql_input
            .update(cx, |i, cx| i.set_value(original, window, cx));
        let error = ds_domain::AppError::new(
            ds_domain::ErrorCategory::DbError,
            "column \"regoin\" does not exist",
        )
        .with_error_code("42703")
        .with_detail("HINT:  Perhaps you meant to reference the column \"orders.region\".")
        .with_remediation("correct the column name on line 3, or let the agent propose a fix. Nothing was changed in the database.");
        let tab_id = self.vm.active_tab_id.expect("sql tab");
        if let Some(tab) = self.vm.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.title = "Revenue by region.sql".to_string();
            tab.dirty = true;
            tab.sql_text = original.to_string();
            tab.query_result = Some(QueryExecutionResult {
                job_id: Uuid::new_v4(),
                status: QueryStatus::Failed,
                result_sets: Vec::new(),
                metrics: QueryMetrics {
                    elapsed_ms: 12,
                    rows_received: 0,
                    affected_rows: None,
                    preview_capped: false,
                    warnings: Vec::new(),
                },
                error: Some(error),
            });
        }
        self.vm.ask.editor_fixes.insert(
            tab_id,
            EditorFixState::Ready {
                agent: AgentKind::ClaudeCode,
                original: original.to_string(),
                fix: ds_agent::EditorFix {
                    explanation:
                        "`orders` has a column named `region`. `regoin` on line 3 looks like a typo."
                            .to_string(),
                    new_sql: fixed,
                },
                asked_at: chrono::Utc::now(),
            },
        );
    }
}
