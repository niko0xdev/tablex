//! diagnostics view and behaviour for the Database Studio shell.

use super::*;

impl StudioShell {
    // -------------------------------------------------------------------------
    // Staged Diagnostics (UI07)
    // -------------------------------------------------------------------------
    pub(super) fn render_diagnostics(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut inner = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(780.0))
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
                            .child("Staged Connectivity Diagnostics"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .when_some(self.selected_profile().cloned(), |el, prof| {
                                el.child(
                                    Button::new("diag-run-selected")
                                        .small()
                                        .primary()
                                        .label(format!("Run for '{}'", prof.name))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.run_diagnostics_for_profile(
                                                prof.clone(),
                                                None,
                                                cx,
                                            );
                                        })),
                                )
                            })
                            .when_some(self.vm.diagnostics.report.clone(), |el, rep| {
                                el.child(
                                    Button::new("diag-export")
                                        .small()
                                        .outline()
                                        .label("Export Sanitized JSON")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(dest) = rfd::FileDialog::new()
                                                .set_file_name("database-studio-diagnostics.json")
                                                .save_file()
                                                && let Ok(json) =
                                                    ds_diagnostics::render_sanitized_report(&rep)
                                            {
                                                let _ = std::fs::write(&dest, json);
                                                this.vm.diagnostics.exported_path =
                                                    Some(dest.display().to_string());
                                                cx.notify();
                                            }
                                        })),
                                )
                            }),
                    ),
            );

        if self.vm.diagnostics.running {
            inner = inner.child(state_banner(
                tokens,
                SemanticTone::Accent,
                "Running 7-Stage Connectivity Probes...",
                "Helpers → Cloud Identity → Target → Tunnel → TLS → DB Auth → SELECT 1.",
                None,
            ));
        } else if let Some(ref rep) = self.vm.diagnostics.report {
            for stage in &rep.stages {
                inner = inner.child(diagnostic_stage_row(tokens, stage));
            }
            if let Some(ref p) = self.vm.diagnostics.exported_path {
                inner = inner.child(state_banner(
                    tokens,
                    SemanticTone::Success,
                    "Sanitized Report Exported",
                    format!("Saved redacted JSON to {p}"),
                    None,
                ));
            }
        } else {
            inner = inner.child(state_banner(
                tokens,
                SemanticTone::Neutral,
                "No Diagnostic Run Yet",
                "Select a profile or click 'Test Connection' in the Connection Wizard to inspect every transport & auth stage.",
                None,
            ));
        }

        div()
            .id("diag-scroll")
            .flex()
            .flex_col()
            .items_center()
            .size_full()
            .p(px(28.0))
            .bg(tokens.canvas)
            .overflow_y_scroll()
            .child(inner)
    }

    /// Staged diagnostics presented as a dialog above the current page.
    pub(super) fn render_diagnostics_dialog(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = self.render_diagnostics(tokens, cx).into_any_element();
        super::ask::dialog_frame(tokens, "Connection check", 720.0, content, div(), cx)
            .into_any_element()
    }
}
