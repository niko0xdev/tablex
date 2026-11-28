//! Activity page: the local query history with search, filters, and purge. Each row says
//! who ran the query (you or a named agent) when that was recorded; older entries carry no
//! source or access and simply show no chip.

use super::data::{page_button, sql_text, tint_pill, tint_pill_icon};
use super::explorer::env_pill;
use super::settings::{PageInput, page_input, page_input_value};
use super::*;
use ds_design_system::{ButtonTone, sizes, type_scale};
use ds_domain::{QueryAccess, QueryHistoryEntry, QuerySource, QueryStatus};
use gpui_kit::{Div, Global};

const SEARCH_KEY: &str = "activity-search";
const OMITTED_SQL: &str = "[SQL omitted by the production privacy policy]";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ActivityFilter {
    #[default]
    All,
    Reads,
    Writes,
    Agent,
    Failed,
}

impl ActivityFilter {
    const ALL: [Self; 5] = [
        Self::All,
        Self::Reads,
        Self::Writes,
        Self::Agent,
        Self::Failed,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Reads => "Reads",
            Self::Writes => "Writes",
            Self::Agent => "Agent",
            Self::Failed => "Failed",
        }
    }
}

/// Whether `entry` belongs under `filter`. Entries recorded before source and access were
/// tracked only leave the filters that need those fields; they are never guessed.
fn filter_matches(entry: &QueryHistoryEntry, filter: ActivityFilter) -> bool {
    match filter {
        ActivityFilter::All => true,
        ActivityFilter::Reads => entry.access == Some(QueryAccess::Read),
        ActivityFilter::Writes => entry.access == Some(QueryAccess::Write),
        ActivityFilter::Agent => entry.source.is_some_and(|s| s.is_agent()),
        ActivityFilter::Failed => entry.status == QueryStatus::Failed,
    }
}

/// Page-local state for the Activity page.
#[derive(Default, Clone)]
pub(super) struct ActivityUi {
    pub(super) filter: ActivityFilter,
    /// Only show queries run on this connection.
    pub(super) connection: Option<Uuid>,
    connection_menu: bool,
    confirm_purge: bool,
}

impl Global for ActivityUi {}

/// Status icon, text, and tone for a history entry (an icon and text always accompany the
/// tint).
fn status_label(status: QueryStatus) -> (IconName, &'static str, SemanticTone) {
    match status {
        QueryStatus::Completed => (IconName::CircleCheck, "Done", SemanticTone::Success),
        QueryStatus::PartialCapReached => (
            IconName::CircleCheck,
            "Done, row cap reached",
            SemanticTone::Warning,
        ),
        QueryStatus::Failed => (IconName::CircleX, "Failed", SemanticTone::Danger),
        QueryStatus::Cancelled => (IconName::CirclePause, "Cancelled", SemanticTone::Neutral),
        QueryStatus::Queued | QueryStatus::Running | QueryStatus::Cancelling => {
            (IconName::LoaderCircle, "Running", SemanticTone::Accent)
        }
    }
}

/// Group heading for a local calendar day: `Today`, `Yesterday`, or `DD/MM/YYYY`.
fn day_label(day: chrono::NaiveDate, today: chrono::NaiveDate) -> String {
    if day == today {
        "Today".to_string()
    } else if today.pred_opt() == Some(day) {
        "Yesterday".to_string()
    } else {
        day.format("%d/%m/%Y").to_string()
    }
}

/// Duration, row count, and local time columns: `42 ms`, `7`, `14:32`. Unknown values and
/// cancelled runs show an en dash rather than a guess.
fn row_facts(entry: &QueryHistoryEntry, local_time: chrono::NaiveTime) -> [String; 3] {
    let ms = if entry.status == QueryStatus::Cancelled {
        "–".to_string()
    } else {
        format!("{} ms", entry.duration_ms)
    };
    let rows = entry
        .rows_affected_or_returned
        .map_or_else(|| "–".to_string(), |n| n.to_string());
    [ms, rows, local_time.format("%H:%M").to_string()]
}

/// Column widths of the Activity table (status, source, SQL grows, connection, duration,
/// rows, time, actions).
const COL_W: [f32; 8] = [96.0, 140.0, 0.0, 168.0, 64.0, 72.0, 44.0, 64.0];

fn col(i: usize) -> Div {
    let d = div().flex_shrink_0().min_w_0();
    if i == 2 {
        d.flex_1()
    } else {
        d.w(px(COL_W[i]))
    }
}

/// The question "Ask about this" starts a thread with. `None` when the SQL was not stored.
fn ask_about_question(entry: &QueryHistoryEntry) -> Option<String> {
    let sql = entry.sql_text.as_deref()?.trim();
    if sql.is_empty() {
        return None;
    }
    Some(match entry.status {
        QueryStatus::Failed => format!(
            "This query failed on {}. Explain why and suggest a fix:\n{sql}",
            entry.profile_name
        ),
        _ => format!(
            "Explain what this query on {} does and what its result means:\n{sql}",
            entry.profile_name
        ),
    })
}

/// Small source chip: a person for you, sparkles for an agent, branch for Record trace, always with its name.
fn source_chip(t: &AstryxTokens, source: QuerySource) -> Div {
    let (bg, fg, icon) = match source {
        QuerySource::Agent(_) => (t.accent_secondary_bg, t.accent_secondary, IconName::Sparkle),
        QuerySource::Trace => (t.info_bg, t.info, IconName::GitBranch),
        QuerySource::User => (t.surface_raised, t.text_secondary, IconName::User),
    };
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(5.0))
        .max_w_full()
        .h(px(22.0))
        .px(px(9.0))
        .rounded_full()
        .bg(bg)
        .overflow_hidden()
        .whitespace_nowrap()
        .text_size(px(type_scale::SMALL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(lucide(icon, 12.0, fg))
        .child(source.label())
}

impl StudioShell {
    fn activity_environment(&self, entry: &QueryHistoryEntry) -> Option<Environment> {
        self.vm
            .profiles
            .iter()
            .find(|p| p.id == entry.profile_id)
            .map(|p| p.environment)
    }

    pub(super) fn render_history(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens;
        let ui = cx.try_global::<ActivityUi>().cloned().unwrap_or_default();
        let query = page_input_value(cx, SEARCH_KEY).trim().to_lowercase();
        let has_history = !self.vm.history.is_empty();
        let hover = t.surface_hover;
        let conn = ui
            .connection
            .and_then(|id| self.vm.profiles.iter().find(|p| p.id == id));

        // Header: title and description, search, and purge; then the filter chips and the
        // connection filter.
        let title_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(type_scale::HEADING_1))
                            .line_height(px(28.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child("Activity"),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::CODE))
                            .line_height(px(18.0))
                            .text_color(t.text_secondary)
                            .child("Queries run on this Mac, newest first. Production connections do not store SQL text by default."),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .w(px(260.0))
                    .h(px(sizes::ELEMENT_MD))
                    .px(px(10.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.surface_raised)
                    .child(lucide(IconName::Search, 14.0, t.text_muted))
                    .child(div().flex_1().min_w_0().child(PageInput {
                        key: SEARCH_KEY,
                        placeholder: "Search SQL or connection name",
                        icon: None,
                        shell: cx.weak_entity(),
                        on_enter: None,
                        plain: true,
                    })),
            )
            .child(
                page_button(
                    t,
                    ButtonTone::Destructive,
                    Some(IconName::Trash),
                    "Purge history",
                    sizes::ELEMENT_MD,
                    !has_history || ui.confirm_purge,
                )
                .text_size(px(type_scale::BODY))
                .id("activity-purge")
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.vm.history.is_empty() {
                        cx.default_global::<ActivityUi>().confirm_purge = true;
                        cx.notify();
                    }
                })),
            );

        let chips = ActivityFilter::ALL.into_iter().map(|f| {
            let on = ui.filter == f;
            div()
                .id(SharedString::from(format!("activity-filter-{f:?}")))
                .flex()
                .items_center()
                .h(px(28.0))
                .px(px(12.0))
                .rounded_full()
                .bg(if on { t.accent } else { t.surface_raised })
                .text_size(px(type_scale::CODE))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if on { t.on_accent } else { t.text_primary })
                .cursor_pointer()
                .when(!on, |el| el.hover(move |s| s.bg(hover)))
                .child(f.label())
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.default_global::<ActivityUi>().filter = f;
                    cx.notify();
                }))
        });
        let conn_filter: AnyElement = match conn {
            Some(p) => div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .h(px(28.0))
                .pl(px(12.0))
                .pr(px(4.0))
                .rounded_full()
                .bg(t.accent)
                .text_size(px(type_scale::CODE))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.on_accent)
                .child(p.name.clone())
                .child(
                    env_pill(t, p.environment)
                        .h(px(18.0))
                        .px(px(6.0))
                        .text_size(px(10.5)),
                )
                .child(
                    div()
                        .id("activity-conn-clear")
                        .size(px(20.0))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .child(lucide(IconName::X, 12.0, t.on_accent))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.default_global::<ActivityUi>().connection = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
            None => div()
                .id("activity-conn-menu")
                .flex()
                .items_center()
                .gap(px(4.0))
                .h(px(28.0))
                .pl(px(12.0))
                .pr(px(10.0))
                .rounded_full()
                .border_1()
                .border_color(t.border)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .text_size(px(type_scale::CODE))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_secondary)
                .child("All connections")
                .child(lucide(IconName::ChevronDown, 14.0, t.text_secondary))
                .on_click(cx.listener(|_, _, _, cx| {
                    let ui = cx.default_global::<ActivityUi>();
                    ui.connection_menu = !ui.connection_menu;
                    cx.notify();
                }))
                .into_any_element(),
        };
        let menu = (ui.connection_menu && conn.is_none()).then(|| {
            gpui_kit::deferred(
                div()
                    .id("activity-conn-list")
                    .absolute()
                    .top(px(32.0))
                    .left_0()
                    .w(px(240.0))
                    .p(px(6.0))
                    .flex()
                    .flex_col()
                    .rounded(px(radii::PANEL))
                    .bg(t.popover)
                    .shadow(t.shadow_high())
                    .on_mouse_down_out(cx.listener(|_, _, _, cx| {
                        cx.default_global::<ActivityUi>().connection_menu = false;
                        cx.notify();
                    }))
                    .children(self.vm.profiles.iter().map(|p| {
                        let id = p.id;
                        div()
                            .id(SharedString::from(format!("activity-conn-{id}")))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .h(px(32.0))
                            .px(px(10.0))
                            .rounded_full()
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(type_scale::LABEL))
                                    .text_color(t.text_primary)
                                    .child(p.name.clone()),
                            )
                            .child(env_pill(t, p.environment))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                let ui = cx.default_global::<ActivityUi>();
                                ui.connection = Some(id);
                                ui.connection_menu = false;
                                cx.notify();
                            }))
                    })),
            )
        });
        let filters = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .children(chips)
            .child(div().w(px(1.0)).h(px(18.0)).mx(px(4.0)).bg(t.border))
            .child(div().relative().child(conn_filter).children(menu));

        let header = div()
            .flex()
            .flex_shrink_0()
            .flex_col()
            .gap(px(12.0))
            .pt(px(16.0))
            .pr(px(20.0))
            .pb(px(12.0))
            .pl(px(24.0))
            .border_b_1()
            .border_color(t.border_subtle)
            .child(title_row)
            .child(filters);

        let page = div()
            .flex()
            .flex_col()
            .size_full()
            .bg(t.surface)
            .child(header);

        let mut body = div()
            .id("history-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .pt(px(4.0))
            .pr(px(12.0))
            .pb(px(20.0))
            .pl(px(16.0))
            .overflow_y_scroll();

        if ui.confirm_purge {
            body = body.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(12.0))
                    .mt(px(10.0))
                    .mx(px(8.0))
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.danger_bg)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.danger)
                                    .child("Purge all history?"),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::CODE))
                                    .text_color(t.text_primary)
                                    .child(format!(
                                        "This permanently deletes all {} recorded queries on this Mac. It cannot be undone.",
                                        self.vm.history.len()
                                    )),
                            ),
                    )
                    .child(
                        page_button(t, ButtonTone::Secondary, None, "Cancel", sizes::ELEMENT_MD, false)
                            .id("activity-purge-cancel")
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.default_global::<ActivityUi>().confirm_purge = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        page_button(
                            t,
                            ButtonTone::DangerSolid,
                            Some(IconName::Trash),
                            "Purge history",
                            sizes::ELEMENT_MD,
                            false,
                        )
                        .id("activity-purge-confirm")
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.default_global::<ActivityUi>().confirm_purge = false;
                            match this.services.repo.purge_all_history() {
                                Ok(n) => {
                                    this.vm.history.clear();
                                    this.vm.banner_info = Some(format!(
                                        "Purged {n} quer{} from local history.",
                                        if n == 1 { "y" } else { "ies" }
                                    ));
                                }
                                Err(e) => {
                                    this.vm.banner_error = Some((e.message, e.remediation));
                                }
                            }
                            cx.notify();
                        })),
                    ),
            );
        }

        if !has_history {
            return page.child(self.render_activity_empty(
                t,
                "No activity yet",
                "Queries you run from a chat or the SQL editor appear here. Production connections record the run but not the SQL text.",
                false,
                cx,
            ));
        }

        let rows: Vec<&QueryHistoryEntry> = self
            .vm
            .history
            .iter()
            .filter(|e| filter_matches(e, ui.filter))
            .filter(|e| ui.connection.is_none_or(|id| e.profile_id == id))
            .filter(|e| {
                query.is_empty()
                    || e.profile_name.to_lowercase().contains(&query)
                    || e.sql_text
                        .as_deref()
                        .is_some_and(|s| s.to_lowercase().contains(&query))
            })
            .collect();

        if rows.is_empty() {
            return page.child(body).child(self.render_activity_empty(
                t,
                "No matching queries",
                "Try another search, or show every query.",
                true,
                cx,
            ));
        }

        if let Some(p) = conn.filter(|p| p.environment == Environment::Production) {
            body = body.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_start()
                    .gap(px(10.0))
                    .mt(px(10.0))
                    .mx(px(8.0))
                    .mb(px(4.0))
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.prod_bg)
                    .child(div().pt(px(2.0)).child(lucide(IconName::Lock, 14.0, t.prod_fg)))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .text_size(px(type_scale::CODE))
                            .line_height(px(18.0))
                            .text_color(t.prod_fg)
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("{} is a production profile.\u{00a0}", p.name)),
                            )
                            .child("Its SQL text is not stored. Status, source, timing, and row counts are kept so you can still audit what ran."),
                    ),
            );
        }

        let header_cell = |i: usize, label: &'static str, right: bool| {
            col(i)
                .when(right, |el| el.flex().justify_end())
                .child(label)
        };
        body = body.child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(12.0))
                .pt(px(10.0))
                .px(px(8.0))
                .pb(px(6.0))
                .text_size(px(type_scale::SMALL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_muted)
                .child(header_cell(0, "Status", false))
                .child(header_cell(1, "Source", false))
                .child(header_cell(2, "SQL", false))
                .child(header_cell(3, "Connection", false))
                .child(header_cell(4, "Duration", true))
                .child(header_cell(5, "Rows", true))
                .child(header_cell(6, "Time", false))
                .child(col(7)),
        );

        // Group by local calendar day, newest first (the history is already ordered).
        let today = chrono::Local::now().date_naive();
        let mut groups: Vec<(chrono::NaiveDate, Vec<&QueryHistoryEntry>)> = Vec::new();
        for entry in rows {
            let day = entry.executed_at.with_timezone(&chrono::Local).date_naive();
            match groups.last_mut() {
                Some((d, list)) if *d == day => list.push(entry),
                _ => groups.push((day, vec![entry])),
            }
        }
        for (day, entries) in groups {
            body = body.child(
                div()
                    .flex_shrink_0()
                    .pt(px(14.0))
                    .px(px(8.0))
                    .pb(px(6.0))
                    .text_size(px(type_scale::LABEL))
                    .line_height(px(18.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_secondary)
                    .child(day_label(day, today)),
            );
            for entry in entries {
                body = body.child(self.render_activity_row(t, entry, cx));
            }
        }

        page.child(body)
    }

    /// Centred empty state with the two ways to make activity (or a reset for filters).
    fn render_activity_empty(
        &self,
        t: &AstryxTokens,
        title: &'static str,
        body: &'static str,
        filtered: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let pid = self
            .vm
            .selected_profile_id
            .filter(|id| self.vm.active_profile_ids.contains(id))
            .or_else(|| self.vm.active_profile_ids.first().copied());
        let actions = if filtered {
            div().flex().gap(px(8.0)).child(
                page_button(
                    t,
                    ButtonTone::Secondary,
                    None,
                    "Clear filters",
                    sizes::ELEMENT_MD,
                    false,
                )
                .text_size(px(type_scale::BODY))
                .id("activity-clear")
                .on_click(cx.listener(|_, _, window, cx| {
                    let ui = cx.default_global::<ActivityUi>();
                    ui.filter = ActivityFilter::All;
                    ui.connection = None;
                    if let Some(input) = page_input(cx, SEARCH_KEY) {
                        input.update(cx, |i, cx| i.set_value("", window, cx));
                    }
                    cx.notify();
                })),
            )
        } else {
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(8.0))
                .child(
                    page_button(
                        t,
                        ButtonTone::Primary,
                        None,
                        "Ask a question",
                        sizes::ELEMENT_MD,
                        false,
                    )
                    .text_size(px(type_scale::BODY))
                    .id("activity-empty-ask")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_new_thread(window, cx);
                    })),
                )
                .child(
                    page_button(
                        t,
                        ButtonTone::Secondary,
                        None,
                        "Open SQL editor",
                        sizes::ELEMENT_MD,
                        pid.is_none(),
                    )
                    .text_size(px(type_scale::BODY))
                    .id("activity-empty-sql")
                    .when_some(pid, |el, pid| {
                        el.on_click(cx.listener(move |this, _, window, cx| {
                            this.open_new_sql_tab(pid, window, cx);
                        }))
                    }),
                )
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(px(16.0))
            .pt(px(24.0))
            .px(px(32.0))
            .pb(px(64.0))
            .child(
                div()
                    .size(px(44.0))
                    .rounded_full()
                    .bg(t.surface_raised)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(lucide(
                        if filtered {
                            IconName::Search
                        } else {
                            IconName::Clock
                        },
                        20.0,
                        t.text_primary,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .max_w(px(480.0))
                    .child(
                        div()
                            .text_size(px(type_scale::HEADING_1))
                            .line_height(px(28.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_center()
                            .text_size(px(type_scale::BODY))
                            .text_color(t.text_secondary)
                            .child(body),
                    ),
            )
            .child(actions)
    }

    fn render_activity_row(
        &self,
        t: &AstryxTokens,
        entry: &QueryHistoryEntry,
        cx: &mut Context<Self>,
    ) -> Div {
        let (status_icon, label, tone) = status_label(entry.status);
        let (bg, fg) = match tone {
            SemanticTone::Success => (t.success_bg, t.success),
            SemanticTone::Danger => (t.danger_bg, t.danger),
            SemanticTone::Warning => (t.warning_bg, t.warning),
            SemanticTone::Accent => (t.info_bg, t.info),
            _ => (t.surface_raised, t.text_secondary),
        };
        let env = self.activity_environment(entry);
        let profile_exists = env.is_some();
        let pid = entry.profile_id;
        let eid = entry.id;
        let local = entry.executed_at.with_timezone(&chrono::Local);
        let [ms, rows, time] = row_facts(entry, local.time());
        let hover = t.surface_hover;

        let sql_view = match &entry.sql_text {
            Some(sql) => div()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .font_family(type_scale::MONO_FAMILY)
                .text_size(px(type_scale::CODE))
                .line_height(px(18.0))
                .child(sql_text(
                    t,
                    &sql.split_whitespace().collect::<Vec<_>>().join(" "),
                )),
            None => div()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(type_scale::CODE))
                .line_height(px(18.0))
                .italic()
                .text_color(t.text_muted)
                .child(OMITTED_SQL),
        };

        let mono_cell = |i: usize, text: String, right: bool| {
            col(i)
                .flex()
                .when(right, |el| el.justify_end())
                .font_family(type_scale::MONO_FAMILY)
                .text_size(px(type_scale::CODE))
                .text_color(t.text_secondary)
                .child(text)
        };
        let icon_action = |id: String, icon: IconName, enabled: bool| {
            div()
                .id(SharedString::from(id))
                .size(px(28.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .when(enabled, |el| {
                    el.cursor_pointer().hover(move |s| s.bg(hover))
                })
                .child(lucide(
                    icon,
                    14.0,
                    if enabled {
                        t.text_secondary
                    } else {
                        t.text_disabled
                    },
                ))
        };
        let open_sql = entry.sql_text.clone();
        let question = ask_about_question(entry);

        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(12.0))
            .min_h(px(44.0))
            .px(px(8.0))
            .rounded(px(radii::ELEMENT))
            .border_t_1()
            .border_color(t.border_subtle)
            .child(col(0).flex().child(tint_pill_icon(
                status_icon,
                label,
                bg,
                fg,
                type_scale::SMALL,
                22.0,
                9.0,
            )))
            .child(
                col(1)
                    .flex()
                    .children(entry.source.map(|s| source_chip(t, s))),
            )
            .child(col(2).child(sql_view))
            .child(
                col(3)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .map(|el| match env {
                        Some(e) => el.child(env_pill(t, e).px(px(7.0))),
                        None => el.child(tint_pill(
                            "Deleted",
                            t.surface_raised,
                            t.text_secondary,
                            type_scale::CAPTION,
                            20.0,
                            7.0,
                        )),
                    })
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_secondary)
                            .child(entry.profile_name.clone()),
                    ),
            )
            .child(mono_cell(4, ms, true))
            .child(mono_cell(5, rows, true))
            .child(mono_cell(6, time, false))
            .child(
                col(7)
                    .flex()
                    .justify_end()
                    .gap(px(2.0))
                    .child(
                        icon_action(
                            format!("activity-open-{eid}"),
                            IconName::SquareTerminal,
                            open_sql.is_some() && profile_exists,
                        )
                        .when_some(
                            open_sql.filter(|_| profile_exists),
                            |el, sql| {
                                el.on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_sql_in_editor(Some(pid), sql.clone(), window, cx);
                                }))
                            },
                        ),
                    )
                    .child(
                        icon_action(
                            format!("activity-ask-{eid}"),
                            IconName::Sparkle,
                            question.is_some() && profile_exists,
                        )
                        .when_some(
                            question.filter(|_| profile_exists),
                            |el, q| {
                                el.on_click(cx.listener(move |this, _, window, cx| {
                                    this.vm.selected_profile_id = Some(pid);
                                    this.start_new_thread(window, cx);
                                    this.submit_question(Some(q.clone()), window, cx);
                                }))
                            },
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ActivityFilter, ask_about_question, day_label, filter_matches, row_facts, status_label,
    };
    use chrono::{NaiveDate, NaiveTime, Utc};
    use ds_domain::{AgentKind, QueryAccess, QueryHistoryEntry, QuerySource, QueryStatus};
    use uuid::Uuid;

    fn entry(
        source: Option<QuerySource>,
        access: Option<QueryAccess>,
        status: QueryStatus,
    ) -> QueryHistoryEntry {
        QueryHistoryEntry {
            id: Uuid::new_v4(),
            profile_id: Uuid::new_v4(),
            profile_name: "orders-db".to_string(),
            executed_at: Utc::now(),
            duration_ms: 42,
            status,
            rows_affected_or_returned: Some(7),
            statement_hash: "h".to_string(),
            sql_text: Some("SELECT 1".to_string()),
            favourite: false,
            source,
            access,
        }
    }

    #[test]
    fn day_labels_use_today_yesterday_then_uk_dates() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();
        assert_eq!(day_label(today, today), "Today");
        assert_eq!(
            day_label(NaiveDate::from_ymd_opt(2026, 11, 27).unwrap(), today),
            "Yesterday"
        );
        assert_eq!(
            day_label(NaiveDate::from_ymd_opt(2026, 11, 7).unwrap(), today),
            "07/11/2026"
        );
    }

    #[test]
    fn statuses_carry_a_symbol_and_text() {
        assert_eq!(status_label(QueryStatus::Completed).1, "Done");
        assert_eq!(status_label(QueryStatus::Failed).1, "Failed");
        assert_eq!(status_label(QueryStatus::Cancelled).1, "Cancelled");
    }

    #[test]
    fn filters_never_guess_unknown_source_or_access() {
        let agent_read = entry(
            Some(QuerySource::Agent(AgentKind::ClaudeCode)),
            Some(QueryAccess::Read),
            QueryStatus::Completed,
        );
        let you_write = entry(
            Some(QuerySource::User),
            Some(QueryAccess::Write),
            QueryStatus::Failed,
        );
        let legacy = entry(None, None, QueryStatus::Completed);

        let m = |e: &QueryHistoryEntry, f| filter_matches(e, f);
        assert!(m(&agent_read, ActivityFilter::Reads));
        assert!(m(&agent_read, ActivityFilter::Agent));
        assert!(!m(&agent_read, ActivityFilter::Writes));
        assert!(m(&you_write, ActivityFilter::Writes));
        assert!(m(&you_write, ActivityFilter::Failed));
        assert!(!m(&you_write, ActivityFilter::Agent));
        for f in [
            ActivityFilter::Reads,
            ActivityFilter::Writes,
            ActivityFilter::Agent,
        ] {
            assert!(!m(&legacy, f), "legacy entry must not match {f:?}");
        }
        assert!(m(&legacy, ActivityFilter::All));
    }

    #[test]
    fn row_facts_and_questions_are_truthful() {
        let mut e = entry(None, None, QueryStatus::Completed);
        let at = NaiveTime::from_hms_opt(9, 5, 0).unwrap();
        assert_eq!(row_facts(&e, at), ["42 ms", "7", "09:05"]);
        e.rows_affected_or_returned = None;
        assert_eq!(row_facts(&e, at), ["42 ms", "–", "09:05"]);
        e.status = QueryStatus::Cancelled;
        assert_eq!(row_facts(&e, at)[0], "–");
        assert!(ask_about_question(&e).unwrap().contains("SELECT 1"));
        e.status = QueryStatus::Failed;
        assert!(
            ask_about_question(&e)
                .unwrap()
                .starts_with("This query failed")
        );
        e.sql_text = None;
        assert_eq!(ask_about_question(&e), None);
    }
}
