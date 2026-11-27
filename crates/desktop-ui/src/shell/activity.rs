//! activity view and behaviour for the Database Studio shell.

use super::*;

impl StudioShell {
    // -------------------------------------------------------------------------
    // Query History (UI14)
    // -------------------------------------------------------------------------
    pub(super) fn render_history(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut inner = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(820.0))
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.text_primary)
                            .child("Query History"),
                    )
                    .child(
                        Button::new("hist-purge")
                            .small()
                            .outline()
                            .label("Purge All History")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.services.repo.purge_all_history();
                                this.vm.history.clear();
                                this.vm.banner_info =
                                    Some("Local query history purged.".to_string());
                                cx.notify();
                            })),
                    ),
            );

        if self.vm.history.is_empty() {
            inner = inner.child(state_banner(
                tokens,
                SemanticTone::Neutral,
                "No Recorded History",
                "Executed SQL statements appear here. Production profiles omit SQL text by default.",
                None,
            ));
        } else {
            for entry in self.vm.history.iter().take(60) {
                let sql_opt = entry.sql_text.clone();
                let pid = entry.profile_id;
                let eid = entry.id;
                inner = inner.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .p(px(10.0))
                        .rounded(px(radii::MD))
                        .bg(tokens.surface)
                        .border_1()
                        .border_color(tokens.border)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .font_family("SF Mono")
                                        .text_size(px(12.0))
                                        .text_color(tokens.text_primary)
                                        .child(sql_opt.clone().unwrap_or_else(|| {
                                            "[SQL text omitted by Production privacy policy]"
                                                .to_string()
                                        })),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(tokens.text_muted)
                                        .child(format!(
                                            "{} · {:?} · {} ms · {}",
                                            entry.profile_name,
                                            entry.status,
                                            entry.duration_ms,
                                            entry.executed_at.format("%Y-%m-%d %H:%M:%S UTC")
                                        )),
                                ),
                        )
                        .when_some(sql_opt, |el, sql_text| {
                            el.child(
                                Button::new(SharedString::from(format!("reopen-{eid}")))
                                    .xsmall()
                                    .outline()
                                    .label("Open in Tab")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let mut tab =
                                            OpenWorkspaceTab::new_sql(pid, this.vm.tabs.len() + 1);
                                        tab.sql_text = sql_text.clone();
                                        let tid = tab.id;
                                        this.vm.tabs.push(tab);
                                        this.vm.active_tab_id = Some(tid);
                                        this.vm.route = Some(AppRoute::Workspace);
                                        this.sql_input.update(cx, |i, cx| {
                                            i.set_value(sql_text.clone(), window, cx);
                                        });
                                        cx.notify();
                                    })),
                            )
                        }),
                );
            }
        }

        div()
            .id("history-scroll")
            .flex()
            .flex_col()
            .items_center()
            .size_full()
            .p(px(28.0))
            .bg(tokens.canvas)
            .overflow_y_scroll()
            .child(inner)
    }
}
