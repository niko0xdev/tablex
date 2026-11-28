//! Activity page: the local query history with search, filters, and purge. Each row says
//! who ran the query (you or a named agent) when that was recorded; older entries carry no
//! source or access and simply show no chip.

use super::settings::{
    PageInput, empty_state, icon_label_button, page_column, page_header, page_input,
    page_input_value, page_scroll,
};
use super::*;
use ds_design_system::{ButtonSize, ButtonTone, chip, soft_button, type_scale};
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
    Production,
}

impl ActivityFilter {
    const ALL: [Self; 6] = [
        Self::All,
        Self::Reads,
        Self::Writes,
        Self::Agent,
        Self::Failed,
        Self::Production,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Reads => "Reads",
            Self::Writes => "Writes",
            Self::Agent => "Agent",
            Self::Failed => "Failed",
            Self::Production => "Production",
        }
    }
}

/// Whether `entry` belongs under `filter`. Entries recorded before source and access were
/// tracked only leave the filters that need those fields; they are never guessed.
fn filter_matches(
    entry: &QueryHistoryEntry,
    filter: ActivityFilter,
    env: Option<Environment>,
) -> bool {
    match filter {
        ActivityFilter::All => true,
        ActivityFilter::Reads => entry.access == Some(QueryAccess::Read),
        ActivityFilter::Writes => entry.access == Some(QueryAccess::Write),
        ActivityFilter::Agent => entry.source.is_some_and(|s| s.is_agent()),
        ActivityFilter::Failed => entry.status == QueryStatus::Failed,
        ActivityFilter::Production => env == Some(Environment::Production),
    }
}

/// Page-local state for the Activity page.
#[derive(Default, Clone)]
pub(super) struct ActivityUi {
    pub(super) filter: ActivityFilter,
    confirm_purge: bool,
}

impl Global for ActivityUi {}

/// Status text and tone for a history entry (a symbol and text always accompany the tint).
fn status_label(status: QueryStatus) -> (&'static str, SemanticTone) {
    match status {
        QueryStatus::Completed => ("✓ Done", SemanticTone::Success),
        QueryStatus::PartialCapReached => ("✓ Done, row cap reached", SemanticTone::Warning),
        QueryStatus::Failed => ("✕ Failed", SemanticTone::Danger),
        QueryStatus::Cancelled => ("⏸ Cancelled", SemanticTone::Neutral),
        QueryStatus::Queued | QueryStatus::Running | QueryStatus::Cancelling => {
            ("◌ Running", SemanticTone::Accent)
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

/// `42 ms · 7 rows · 14:32` in local time. Unknown row counts say so with an en dash.
fn row_facts(entry: &QueryHistoryEntry, local_time: chrono::NaiveTime) -> String {
    let rows = match entry.rows_affected_or_returned {
        Some(1) => "1 row".to_string(),
        Some(n) => format!("{n} rows"),
        None => "– rows".to_string(),
    };
    format!(
        "{} ms · {rows} · {}",
        entry.duration_ms,
        local_time.format("%H:%M")
    )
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

/// Small source chip: a person for you, sparkles for an agent, always with its name.
fn source_chip(t: &AstryxTokens, source: QuerySource) -> Div {
    let (bg, fg, icon) = if source.is_agent() {
        (
            t.accent_secondary_bg,
            t.accent_secondary,
            IconName::Sparkles,
        )
    } else {
        (t.surface_raised, t.text_secondary, IconName::User)
    };
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(4.0))
        .h(px(20.0))
        .px(px(8.0))
        .rounded_full()
        .bg(bg)
        .text_size(px(type_scale::CAPTION))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(lucide(icon, 11.0, fg))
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

    fn activity_matches(&self, entry: &QueryHistoryEntry, filter: ActivityFilter) -> bool {
        filter_matches(entry, filter, self.activity_environment(entry))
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

        let purge = icon_label_button(
            t,
            ButtonTone::Secondary,
            ButtonSize::Medium,
            IconName::Trash,
            "Purge all history",
            !has_history || ui.confirm_purge,
        )
        .id("activity-purge")
        .on_click(cx.listener(move |this, _, _, cx| {
            if !this.vm.history.is_empty() {
                cx.default_global::<ActivityUi>().confirm_purge = true;
                cx.notify();
            }
        }))
        .into_any_element();

        let mut column = page_column().child(page_header(
            t,
            "Activity",
            "Queries run on this Mac, newest first. Production connections do not store SQL text by default.",
            Some(purge),
        ));

        if ui.confirm_purge {
            column = column.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .px(px(16.0))
                    .py(px(14.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.danger_bg)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .text_size(px(type_scale::LABEL))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.danger)
                                    .child(lucide(IconName::TriangleAlert, 14.0, t.danger))
                                    .child("Purge all history?"),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(t.danger)
                                    .child(format!(
                                        "This permanently deletes all {} recorded queries on this Mac. It cannot be undone.",
                                        self.vm.history.len()
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(
                                soft_button(t, ButtonTone::Ghost, ButtonSize::Small, "Cancel", false)
                                    .id("activity-purge-cancel")
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.default_global::<ActivityUi>().confirm_purge = false;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                soft_button(
                                    t,
                                    ButtonTone::Destructive,
                                    ButtonSize::Small,
                                    "Purge history",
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
                    ),
            );
        }

        if !has_history {
            column = column.child(empty_state(
                t,
                IconName::Clock,
                "No activity yet",
                "Queries you run from a thread or the SQL editor appear here. Production connections record the run but not the SQL text.",
            ));
            return page_scroll("history-scroll", column);
        }

        // Search, then the filter chips on their own row.
        let shell = cx.weak_entity();
        let toolbar = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(PageInput {
                key: SEARCH_KEY,
                placeholder: "Search SQL or connection name",
                icon: Some((IconName::Search, t.text_secondary)),
                shell,
                on_enter: None,
            })
            .child(div().flex().flex_wrap().gap(px(6.0)).children(
                ActivityFilter::ALL.into_iter().map(|f| {
                    let count = self
                        .vm
                        .history
                        .iter()
                        .filter(|e| self.activity_matches(e, f))
                        .count();
                    chip(t, format!("{} {count}", f.label()), ui.filter == f)
                        .id(SharedString::from(format!("activity-filter-{f:?}")))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.default_global::<ActivityUi>().filter = f;
                            cx.notify();
                        }))
                }),
            ));
        column = column.child(toolbar);

        let rows: Vec<&QueryHistoryEntry> = self
            .vm
            .history
            .iter()
            .filter(|e| self.activity_matches(e, ui.filter))
            .filter(|e| {
                query.is_empty()
                    || e.profile_name.to_lowercase().contains(&query)
                    || e.sql_text
                        .as_deref()
                        .is_some_and(|s| s.to_lowercase().contains(&query))
            })
            .collect();

        if rows.is_empty() {
            column = column.child(
                empty_state(
                    t,
                    IconName::Search,
                    "No matching queries",
                    "Try another search or show every query.",
                )
                .child(
                    soft_button(
                        t,
                        ButtonTone::Secondary,
                        ButtonSize::Small,
                        "Clear filters",
                        false,
                    )
                    .id("activity-clear")
                    .on_click(cx.listener(|_, _, window, cx| {
                        cx.default_global::<ActivityUi>().filter = ActivityFilter::All;
                        if let Some(input) = page_input(cx, SEARCH_KEY) {
                            input.update(cx, |i, cx| i.set_value("", window, cx));
                        }
                        cx.notify();
                    })),
                ),
            );
            return page_scroll("history-scroll", column);
        }

        if ui.filter == ActivityFilter::Production {
            column = column.child(state_banner(
                t,
                SemanticTone::Neutral,
                "Production connections do not store SQL text by default",
                "Status, source, timing, and row counts are still kept, so you can audit what ran.",
                None,
            ));
        }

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
            let mut list = div()
                .flex()
                .flex_col()
                .rounded(px(radii::CONTAINER))
                .bg(t.surface)
                .border_1()
                .border_color(t.border);
            for (i, entry) in entries.into_iter().enumerate() {
                list = list.child(self.render_activity_row(t, i == 0, entry, cx));
            }
            column = column.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(type_scale::SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_secondary)
                            .child(day_label(day, today)),
                    )
                    .child(list),
            );
        }

        page_scroll("history-scroll", column)
    }

    fn render_activity_row(
        &self,
        t: &AstryxTokens,
        first: bool,
        entry: &QueryHistoryEntry,
        cx: &mut Context<Self>,
    ) -> Div {
        let (label, tone) = status_label(entry.status);
        let env = self.activity_environment(entry);
        let profile_exists = env.is_some();
        let pid = entry.profile_id;
        let eid = entry.id;
        let local = entry.executed_at.with_timezone(&chrono::Local);

        let sql_view = match &entry.sql_text {
            Some(sql) => div()
                .line_clamp(2)
                .font_family(type_scale::MONO_FAMILY)
                .text_size(px(type_scale::CODE))
                .line_height(px(19.0))
                .text_color(t.text_primary)
                .child(sql.trim().to_string()),
            None => div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(type_scale::SMALL))
                .text_color(t.text_secondary)
                .child(lucide(IconName::EyeOff, 13.0, t.text_secondary))
                .child(OMITTED_SQL),
        };

        let mut meta = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(status_pill(t, label, tone))
            .when_some(entry.source, |el, s| el.child(source_chip(t, s)))
            .child(
                div()
                    .text_size(px(type_scale::SMALL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_primary)
                    .child(entry.profile_name.clone()),
            );
        meta = match env {
            Some(e) => meta.child(env_badge(t, e)),
            None => meta.child(status_pill(t, "Connection deleted", SemanticTone::Neutral)),
        };
        meta = meta.child(
            div()
                .text_size(px(type_scale::CAPTION))
                .text_color(t.text_secondary)
                .child(row_facts(entry, local.time())),
        );

        let open_action = entry.sql_text.clone().map(|sql| {
            icon_label_button(
                t,
                ButtonTone::Ghost,
                ButtonSize::Small,
                IconName::SquareTerminal,
                "Open in editor",
                !profile_exists,
            )
            .id(SharedString::from(format!("activity-open-{eid}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.vm.profiles.iter().any(|p| p.id == pid) {
                    this.open_sql_in_editor(Some(pid), sql.clone(), window, cx);
                }
            }))
        });
        let ask_action = ask_about_question(entry).map(|question| {
            icon_label_button(
                t,
                ButtonTone::Ghost,
                ButtonSize::Small,
                IconName::Sparkles,
                "Ask about this",
                !profile_exists,
            )
            .id(SharedString::from(format!("activity-ask-{eid}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.vm.profiles.iter().any(|p| p.id == pid) {
                    this.vm.selected_profile_id = Some(pid);
                    this.start_new_thread(window, cx);
                    this.submit_question(Some(question.clone()), window, cx);
                }
            }))
        });

        div()
            .flex()
            .items_start()
            .gap(px(12.0))
            .px(px(16.0))
            .py(px(14.0))
            .when(!first, |el| el.border_t_1().border_color(t.border_subtle))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .flex_1()
                    .min_w_0()
                    .child(meta)
                    .child(sql_view),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .gap(px(4.0))
                    .when_some(open_action, |el, a| el.child(a))
                    .when_some(ask_action, |el, a| el.child(a)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ActivityFilter, ask_about_question, day_label, filter_matches, row_facts, status_label,
    };
    use chrono::{NaiveDate, NaiveTime, Utc};
    use ds_domain::{
        AgentKind, Environment, QueryAccess, QueryHistoryEntry, QuerySource, QueryStatus,
    };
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
        assert_eq!(status_label(QueryStatus::Completed).0, "✓ Done");
        assert_eq!(status_label(QueryStatus::Failed).0, "✕ Failed");
        assert!(
            status_label(QueryStatus::Cancelled)
                .0
                .ends_with("Cancelled")
        );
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

        let m = |e: &QueryHistoryEntry, f| filter_matches(e, f, Some(Environment::Dev));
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
        assert!(filter_matches(
            &legacy,
            ActivityFilter::Production,
            Some(Environment::Production)
        ));
        assert!(!filter_matches(&legacy, ActivityFilter::Production, None));
    }

    #[test]
    fn row_facts_and_questions_are_truthful() {
        let mut e = entry(None, None, QueryStatus::Completed);
        let at = NaiveTime::from_hms_opt(9, 5, 0).unwrap();
        assert_eq!(row_facts(&e, at), "42 ms · 7 rows · 09:05");
        e.rows_affected_or_returned = None;
        assert_eq!(row_facts(&e, at), "42 ms · – rows · 09:05");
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
