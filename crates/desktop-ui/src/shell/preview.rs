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
use ds_agent::{AgentPlan, DetectedAgent, PlanStep, SignInState, StepAccess, StepPolicy};
use ds_domain::{
    AgentKind, AgentMode, ColumnMeta, ConnectionProfile, EngineKind, Environment, HelperStatus,
    NamespaceMeta, QueryHistoryEntry, QueryMetrics, QueryStatus, Row, SchemaObject,
    SchemaObjectKind, ThemeMode, TypedValue,
};
use ds_engine::{AppServices, QueryExecutionResult, query::QueryResultSet};
use gpui_kit::assets::AllAssets;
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
        Arc::new(AllAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(gpui_kit::init);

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
    let base: [(&'static str, Setup); 23] = [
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
            s.preview_thread(w, cx);
            let thread = &s.vm.ask.threads[0];
            let (th, tu) = (thread.id, thread.turns[0].id);
            s.open_review(th, tu, 2, w, cx);
        }),
        ("07-thread-production", |s, w, cx| {
            s.preview_production(w, cx)
        }),
        ("08-search-or-ask", |s, w, cx| {
            s.preview_thread(w, cx);
            s.vm.show_command_palette = true;
            s.palette_input
                .update(cx, |i, cx| i.set_value("revenue", w, cx));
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
                    message: "the agent exited with status 1: Invalid API key · Please run /login"
                        .to_string(),
                    remediation: Some(
                        "Sign in with `claude` in Terminal first, then try again.".to_string(),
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
            if let Some(input) =
                s.vm.ask
                    .review
                    .as_ref()
                    .and_then(|r| r.confirm_input.clone())
            {
                input.update(cx, |i, cx| i.set_value("custo", w, cx));
            }
        }),
        ("17-review-destructive-confirmed", |s, w, cx| {
            s.preview_destructive_review(w, cx);
            if let Some(input) =
                s.vm.ask
                    .review
                    .as_ref()
                    .and_then(|r| r.confirm_input.clone())
            {
                input.update(cx, |i, cx| i.set_value("customers", w, cx));
            }
        }),
        ("18-review-running", |s, w, cx| {
            s.preview_update_review(w, cx);
            s.preview_set_step(StepStatus::Running);
        }),
        ("19-review-failed-rolled-back", |s, w, cx| {
            s.preview_update_review(w, cx);
            let outcome = WriteOutcome::RolledBack {
                error: "relation \"customer_dupes\" does not exist (SQLSTATE 42P01)".to_string(),
            };
            s.preview_set_step(StepStatus::Failed(outcome.summary("orders")));
            let (turn, step) = s.preview_review_key();
            s.vm.ask.write_outcomes.insert((turn, step), outcome);
        }),
        ("20-review-blocked-production", |s, w, cx| {
            s.preview_production(w, cx);
            let thread = &s.vm.ask.threads[0];
            let (th, tu) = (thread.id, thread.turns[0].id);
            s.open_review(th, tu, 2, w, cx);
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
    let dark: [(&'static str, Setup); 11] = [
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
        ("32-dark-agent-picker", |s, w, cx| {
            s.preview_home(w, cx);
            s.vm.ask.show_agent_picker = true;
        }),
        ("33-dark-review-destructive", |s, w, cx| {
            s.preview_destructive_review(w, cx);
        }),
        ("34-dark-editor-fix", |s, w, cx| s.preview_editor_fix(w, cx)),
        ("35-dark-thread-planning", |s, w, cx| {
            s.preview_thread(w, cx);
            s.preview_push_turn(TurnStatus::Planning, Some(7));
        }),
        ("36-dark-palette", |s, w, cx| {
            s.preview_thread(w, cx);
            s.preview_drafts();
            s.vm.show_command_palette = true;
            s.palette_input
                .update(cx, |i, cx| i.set_value("order", w, cx));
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
    let orders = ConnectionProfile::new_network(
        "orders-db",
        EngineKind::Postgres,
        "db.staging.example.com",
        5432,
        "orders",
        "analyst",
        Environment::Staging,
    );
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

fn region_result() -> QueryExecutionResult {
    let row = |region: &str, orders: i64, revenue: &str| Row {
        cells: vec![
            TypedValue::Text(region.to_string()),
            TypedValue::Int(orders),
            TypedValue::Text(revenue.to_string()),
        ],
    };
    QueryExecutionResult {
        job_id: Uuid::new_v4(),
        status: QueryStatus::Completed,
        result_sets: vec![QueryResultSet {
            columns: vec![
                ColumnMeta {
                    name: "region".to_string(),
                    type_name: "text".to_string(),
                    nullable: Some(false),
                },
                ColumnMeta {
                    name: "orders".to_string(),
                    type_name: "bigint".to_string(),
                    nullable: Some(false),
                },
                ColumnMeta {
                    name: "revenue_gbp".to_string(),
                    type_name: "numeric".to_string(),
                    nullable: Some(false),
                },
            ],
            rows: vec![
                row("London", 1284, "182400.00"),
                row("Manchester", 642, "88120.50"),
                row("Edinburgh", 410, "57990.00"),
                row("Bristol", 377, "51230.25"),
                row("Cardiff", 198, "24870.00"),
            ],
            affected_rows: None,
        }],
        metrics: QueryMetrics {
            elapsed_ms: 42,
            rows_received: 5,
            affected_rows: None,
            preview_capped: false,
            warnings: Vec::new(),
        },
        error: None,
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
                table("orders", 48_210),
                table("customers", 9_874),
                table("order_items", 131_502),
                table("regions", 12),
            ],
        );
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

    fn preview_plan_thread(&mut self, profile_idx: usize, mode: AgentMode) -> AgentThread {
        let profile = &self.vm.profiles[profile_idx];
        let env = profile.environment;
        let readonly = profile.readonly;
        let plan = AgentPlan {
            summary: "I’ll total last month’s paid orders by region, compare them with the month before, and you can keep the result as a reporting view if it looks right.".to_string(),
            answer: None,
            steps: vec![
                PlanStep::new(
                    0,
                    "Revenue by region, last 30 days".to_string(),
                    "SELECT r.name AS region, count(*) AS orders, sum(o.total) AS revenue_gbp\nFROM orders o\nJOIN regions r ON r.id = o.region_id\nWHERE o.status = 'paid' AND o.created_at >= now() - interval '30 days'\nGROUP BY r.name\nORDER BY revenue_gbp DESC\nLIMIT 200".to_string(),
                    Some("Joins orders to regions and sums paid totals.".to_string()),
                ),
                PlanStep::new(
                    1,
                    "Compare with the previous 30 days".to_string(),
                    "SELECT r.name AS region, sum(o.total) AS revenue_gbp\nFROM orders o JOIN regions r ON r.id = o.region_id\nWHERE o.status = 'paid'\n  AND o.created_at >= now() - interval '60 days'\n  AND o.created_at < now() - interval '30 days'\nGROUP BY r.name\nLIMIT 200".to_string(),
                    Some("Same totals for the month before, so the change is visible.".to_string()),
                ),
                PlanStep::new(
                    2,
                    "Save the result as a reporting view".to_string(),
                    "CREATE VIEW reporting.revenue_by_region_30d AS\nSELECT r.name AS region, sum(o.total) AS revenue_gbp\nFROM orders o JOIN regions r ON r.id = o.region_id\nWHERE o.status = 'paid' AND o.created_at >= now() - interval '30 days'\nGROUP BY r.name".to_string(),
                    Some("Optional: lets dashboards reuse the numbers.".to_string()),
                ),
            ],
            follow_ups: vec![
                "Which products drove London’s revenue?".to_string(),
                "Show the weekly trend for the top three regions".to_string(),
            ],
        };
        let steps = plan
            .steps
            .iter()
            .enumerate()
            .map(|(i, s)| StepRun {
                policy: ds_agent::step_policy(
                    s,
                    ds_agent::effective_mode(mode, env),
                    env,
                    readonly,
                ),
                status: if i == 0 {
                    StepStatus::Done(Box::new(region_result()))
                } else {
                    StepStatus::Proposed
                },
                show_sql: s.access == StepAccess::Write || i == 0,
            })
            .collect::<Vec<_>>();
        AgentThread {
            id: Uuid::new_v4(),
            title: "Revenue by region, last 30 days".to_string(),
            profile_id: Some(profile.id),
            agent: AgentKind::ClaudeCode,
            mode: ds_agent::effective_mode(mode, env),
            created_at: chrono::Utc::now(),
            turns: vec![ThreadTurn {
                id: Uuid::new_v4(),
                question: "What was revenue by region over the last 30 days, and how does it compare with the month before?".to_string(),
                asked_at: chrono::Utc::now(),
                status: TurnStatus::Ready,
                plan: Some(plan),
                steps,
                summary: None,
                summary_follow_ups: Vec::new(),
                planning_tables: None,
            }],
        }
    }

    fn preview_thread(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.preview_home(window, cx);
        let thread = self.preview_plan_thread(0, AgentMode::Plan);
        self.vm.ask.active_thread_id = Some(thread.id);
        self.vm.ask.threads = vec![
            thread,
            sample_side_thread("Merge duplicate customers", true),
            sample_side_thread("Why did sign-ups dip on 24/11?", false),
        ];
    }

    fn preview_production(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.preview_home(window, cx);
        let prod = self.vm.profiles[1].id;
        self.vm.selected_profile_id = Some(prod);
        self.vm.active_profile_ids.push(prod);
        self.vm.ask.mode = AgentMode::Act;
        let thread = self.preview_plan_thread(1, AgentMode::Act);
        self.vm.ask.active_thread_id = Some(thread.id);
        self.vm.ask.threads = vec![thread];
    }
}

impl StudioShell {
    /// Replaces the active preview thread's turns with one turn in `status`.
    fn preview_push_turn(&mut self, status: TurnStatus, tables: Option<usize>) {
        if let Some(t) = self.vm.ask.threads.first_mut() {
            let mut turn = t.turns[0].clone();
            turn.id = Uuid::new_v4();
            turn.question = "Which customers ordered more than five times?".to_string();
            turn.status = status;
            turn.plan = None;
            turn.steps.clear();
            turn.planning_tables = tables;
            // Show only the new turn so the state is visible without scrolling.
            t.turns = vec![turn];
        }
    }

    /// A thread whose only turn proposes one write step, with the review dialog open on it.
    fn preview_write_review(
        &mut self,
        sql: &str,
        title: &str,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.preview_thread(window, cx);
        let step = PlanStep::new(
            0,
            "Merge duplicate customers".to_string(),
            sql.to_string(),
            Some("Re-points the duplicates to the customer that is kept.".to_string()),
        );
        let env = self.vm.profiles[0].environment;
        let policy = ds_agent::step_policy(&step, AgentMode::Act, env, false);
        let profile_id = self.vm.profiles[0].id;
        let thread = AgentThread {
            id: Uuid::new_v4(),
            title: title.to_string(),
            profile_id: Some(profile_id),
            agent: AgentKind::ClaudeCode,
            mode: AgentMode::Act,
            created_at: chrono::Utc::now(),
            turns: vec![ThreadTurn {
                id: Uuid::new_v4(),
                question: "Merge the duplicate customers into the oldest record.".to_string(),
                asked_at: chrono::Utc::now(),
                status: TurnStatus::Ready,
                plan: Some(AgentPlan {
                    summary: String::new(),
                    answer: None,
                    steps: vec![step],
                    follow_ups: Vec::new(),
                }),
                steps: vec![StepRun {
                    policy,
                    status: StepStatus::Proposed,
                    show_sql: true,
                }],
                summary: None,
                summary_follow_ups: Vec::new(),
                planning_tables: Some(4),
            }],
        };
        let (th, tu) = (thread.id, thread.turns[0].id);
        self.vm.ask.active_thread_id = Some(th);
        self.vm.ask.threads.insert(0, thread);
        self.open_review(th, tu, 0, window, cx);
    }

    fn preview_update_review(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.preview_write_review(
            "UPDATE orders o\nSET customer_id = d.keep_id\nFROM customer_dupes d\nWHERE o.customer_id = ANY (d.duplicate_ids)",
            "Merge duplicate customers",
            window,
            cx,
        );
        // Sample planner estimate for the fictitious Acme database.
        if let Some(r) = self.vm.ask.review.as_mut() {
            r.estimate = RowEstimate::Rows(23);
        }
    }

    fn preview_destructive_review(
        &mut self,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.preview_write_review(
            "DELETE FROM customers c\nUSING customer_dupes d\nWHERE c.id = ANY (d.duplicate_ids)",
            "Merge duplicate customers",
            window,
            cx,
        );
        if let Some(r) = self.vm.ask.review.as_mut() {
            r.estimate = RowEstimate::Rows(16);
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

    fn preview_drafts(&mut self) {
        let pid = self.vm.profiles[0].id;
        self.vm.palette_drafts = vec![ds_domain::WorkspaceTab {
            id: Uuid::new_v4(),
            profile_id: pid,
            title: "Orders by region".to_string(),
            kind: ds_domain::TabKind::Sql,
            namespace: None,
            object_name: None,
            sql_draft: "SELECT region, count(*) FROM orders GROUP BY region".to_string(),
            dirty: false,
        }];
    }

    fn preview_editor_fix(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.preview_home(window, cx);
        let pid = self.vm.profiles[0].id;
        self.open_new_sql_tab(pid, window, cx);
        let original = "-- Revenue by region, last 30 days (paid GBP orders)\nSELECT\n  regoin,\n  count(*) AS orders,\n  sum(total) AS revenue\nFROM orders\nWHERE status = 'paid'\nGROUP BY region\nORDER BY revenue DESC;\n";
        let fixed = original.replace("  regoin,", "  region,");
        self.sql_input
            .update(cx, |i, cx| i.set_value(original, window, cx));
        let error = ds_domain::AppError::new(
            ds_domain::ErrorCategory::DbError,
            "column \"regoin\" does not exist",
        )
        .with_error_code("42703")
        .with_remediation("Check the column name, or let the agent propose a fix. Nothing was changed in the database.");
        let tab_id = self.vm.active_tab_id.expect("sql tab");
        if let Some(tab) = self.vm.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.sql_text = original.to_string();
            tab.query_result = Some(QueryExecutionResult {
                job_id: Uuid::new_v4(),
                status: QueryStatus::Failed,
                result_sets: Vec::new(),
                metrics: QueryMetrics {
                    elapsed_ms: 4,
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
                        "orders has a column named region; regoin on line 3 looks like a typo."
                            .to_string(),
                    new_sql: fixed,
                },
                asked_at: chrono::Utc::now(),
            },
        );
    }
}

fn sample_side_thread(title: &str, waiting_write: bool) -> AgentThread {
    let step = PlanStep::new(
        0,
        "Merge duplicates".to_string(),
        if waiting_write {
            "UPDATE orders SET customer_id = 17 WHERE customer_id = 42".to_string()
        } else {
            "SELECT 1".to_string()
        },
        None,
    );
    let policy = if waiting_write {
        StepPolicy::NeedsApproval
    } else {
        StepPolicy::AutoRun
    };
    AgentThread {
        id: Uuid::new_v4(),
        title: title.to_string(),
        profile_id: None,
        agent: AgentKind::ClaudeCode,
        mode: AgentMode::Plan,
        created_at: chrono::Utc::now(),
        turns: vec![ThreadTurn {
            id: Uuid::new_v4(),
            question: title.to_string(),
            asked_at: chrono::Utc::now(),
            status: TurnStatus::Ready,
            plan: Some(AgentPlan {
                summary: String::new(),
                answer: None,
                steps: vec![step],
                follow_ups: Vec::new(),
            }),
            steps: vec![StepRun {
                policy,
                status: if waiting_write {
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
