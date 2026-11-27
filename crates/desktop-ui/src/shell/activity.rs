//! Activity page: the local query history with search, filters, and purge.

use super::settings::{
    PageInput, empty_state, icon_label_button, page_column, page_header, page_input,
    page_input_value, page_scroll,
};
use super::*;
use ds_design_system::{ButtonSize, ButtonTone, chip, soft_button, type_scale};
use ds_domain::{QueryHistoryEntry, QueryStatus};
use gpui_kit::{Div, Global};

const SEARCH_KEY: &str = "activity-search";
const OMITTED_SQL: &str = "[SQL text omitted by Production privacy policy]";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ActivityFilter {
    #[default]
    All,
    Succeeded,
    Failed,
    Production,
}

impl ActivityFilter {
    const ALL: [Self; 4] = [Self::All, Self::Succeeded, Self::Failed, Self::Production];

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Succeeded => "Succeeded",
            Self::Failed => "Failed",
            Self::Production => "Production",
        }
    }
}

/// Page-local state for the Activity page.
#[derive(Default, Clone)]
struct ActivityUi {
    filter: ActivityFilter,
    confirm_purge: bool,
}

impl Global for ActivityUi {}

/// Status text and tone for a history entry (text always accompanies the tint).
fn status_label(status: QueryStatus) -> (&'static str, SemanticTone) {
    match status {
        QueryStatus::Completed => ("✓ Succeeded", SemanticTone::Success),
        QueryStatus::PartialCapReached => ("✓ Row cap reached", SemanticTone::Warning),
        QueryStatus::Failed => ("✕ Failed", SemanticTone::Danger),
        QueryStatus::Cancelled => ("– Cancelled", SemanticTone::Neutral),
        QueryStatus::Queued | QueryStatus::Running | QueryStatus::Cancelling => {
            ("◌ Running", SemanticTone::Accent)
        }
    }
}

fn is_success(status: QueryStatus) -> bool {
    matches!(
        status,
        QueryStatus::Completed | QueryStatus::PartialCapReached
    )
}

/// UK date and 24-hour UTC time, e.g. `27/11/2026 14:05 UTC`.
fn format_executed_at(at: chrono::DateTime<Utc>) -> String {
    at.format("%d/%m/%Y %H:%M UTC").to_string()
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
        match filter {
            ActivityFilter::All => true,
            ActivityFilter::Succeeded => is_success(entry.status),
            ActivityFilter::Failed => entry.status == QueryStatus::Failed,
            ActivityFilter::Production => {
                self.activity_environment(entry) == Some(Environment::Production)
            }
        }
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

        // Search and filters.
        let shell = cx.weak_entity();
        let toolbar = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(div().flex_1().min_w_0().child(PageInput {
                key: SEARCH_KEY,
                placeholder: "Search SQL or connection name",
                icon: Some((IconName::Search, t.text_secondary)),
                shell,
                on_enter: None,
            }))
            .child(
                div()
                    .flex()
                    .gap(px(6.0))
                    .children(ActivityFilter::ALL.into_iter().map(|f| {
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
                    })),
            );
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

        let mut list = div()
            .flex()
            .flex_col()
            .rounded(px(radii::CONTAINER))
            .bg(t.surface)
            .border_1()
            .border_color(t.border);
        for (i, entry) in rows.into_iter().enumerate() {
            list = list.child(self.render_activity_row(t, i == 0, entry, cx));
        }
        column = column.child(list);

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
                .child(format!(
                    "{} ms · {}{}",
                    entry.duration_ms,
                    format_executed_at(entry.executed_at),
                    entry
                        .rows_affected_or_returned
                        .map(|n| format!(" · {n} row(s)"))
                        .unwrap_or_default()
                )),
        );

        let action = entry.sql_text.clone().map(|sql| {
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
            .when_some(action, |el, a| el.child(a))
    }
}

#[cfg(test)]
mod tests {
    use super::{format_executed_at, is_success, status_label};
    use chrono::{TimeZone, Utc};
    use ds_domain::QueryStatus;

    #[test]
    fn timestamps_use_uk_dates_and_utc() {
        let at = Utc.with_ymd_and_hms(2026, 11, 7, 9, 5, 0).unwrap();
        assert_eq!(format_executed_at(at), "07/11/2026 09:05 UTC");
    }

    #[test]
    fn statuses_carry_text_and_success_includes_capped_reads() {
        assert!(is_success(QueryStatus::Completed));
        assert!(is_success(QueryStatus::PartialCapReached));
        assert!(!is_success(QueryStatus::Failed));
        assert!(status_label(QueryStatus::Failed).0.contains("Failed"));
    }
}
