//! Connection check dialog: the seven staged diagnostics, a tally, sanitised export, and an
//! optional hand-off to the local agent when a stage fails.

use super::settings::icon_label_button;
use super::*;
use ds_design_system::{ButtonSize, ButtonTone, soft_button, type_scale};
use ds_domain::{DiagnosticReport, DiagnosticStageResult, StageOutcome};
use gpui_kit::{Div, Global};

/// Where the open connection check was started from.
#[derive(Default, Clone, Copy)]
pub(super) struct DiagnosticsOrigin {
    /// True when started from the connection dialog, so the user can go back to it.
    pub from_wizard: bool,
}

impl Global for DiagnosticsOrigin {}

/// The seven stages, in the order they run, shown while a check is in progress.
const STAGE_TITLES: [&str; 7] = [
    "Helper availability",
    "Cloud identity",
    "Target resolution",
    "Network or tunnel",
    "TLS verification",
    "Database authentication",
    "Safe query (SELECT 1)",
];

fn outcome_word(outcome: StageOutcome) -> &'static str {
    match outcome {
        StageOutcome::Pending => "pending",
        StageOutcome::Running => "running",
        StageOutcome::Passed => "passed",
        StageOutcome::Warning => "warning",
        StageOutcome::Failed => "failed",
        StageOutcome::Skipped => "skipped",
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Tally {
    passed: usize,
    warnings: usize,
    failed: usize,
    skipped: usize,
}

fn tally(stages: &[DiagnosticStageResult]) -> Tally {
    let mut out = Tally::default();
    for s in stages {
        match s.outcome {
            StageOutcome::Passed => out.passed += 1,
            StageOutcome::Warning => out.warnings += 1,
            StageOutcome::Failed => out.failed += 1,
            StageOutcome::Skipped => out.skipped += 1,
            StageOutcome::Pending | StageOutcome::Running => {}
        }
    }
    out
}

/// Question for the agent, built only from stage titles, outcomes, summaries, and
/// remediations. Profile names, transport details, and secrets are never included.
fn explain_question(stages: &[DiagnosticStageResult]) -> String {
    let mut q = String::from(
        "My database connection check failed. Explain the most likely cause and the steps to fix it. Stage results:\n",
    );
    for s in stages {
        q.push_str(&format!(
            "- {}: {} – {}",
            s.title,
            outcome_word(s.outcome),
            s.summary
        ));
        if let Some(rem) = &s.remediation {
            q.push_str(&format!(" (suggested fix: {rem})"));
        }
        q.push('\n');
    }
    q
}

impl StudioShell {
    pub(super) fn render_diagnostics(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens;
        let origin = cx
            .try_global::<DiagnosticsOrigin>()
            .copied()
            .unwrap_or_default();
        let running = self.vm.diagnostics.running;
        let report = self.vm.diagnostics.report.clone();
        // Offer "Back to connection" only while the check belongs to the open draft.
        let origin = DiagnosticsOrigin {
            from_wizard: origin.from_wizard
                && (running
                    || report
                        .as_ref()
                        .is_some_and(|r| r.profile_name == self.vm.wizard.to_profile().name)),
        };

        let mut body = div().flex().flex_col().gap(px(16.0)).pb(px(4.0));

        // Profile header.
        body = body.child(match (&report, running) {
            (_, true) => header_block(
                t,
                IconName::LoaderCircle,
                "Checking connection…",
                "Running the seven stages in order. This can take up to a minute for cloud routes.",
            ),
            (Some(rep), false) => {
                let block = header_block(
                    t,
                    IconName::Database,
                    &rep.profile_name,
                    &format!("{} · {}", rep.engine, rep.transport_summary),
                );
                // Environment of the matching draft or saved profile, so production is
                // always marked in this dialog too.
                let env = if origin.from_wizard {
                    Some(self.vm.wizard.environment)
                } else {
                    self.vm
                        .profiles
                        .iter()
                        .find(|p| p.name == rep.profile_name)
                        .map(|p| p.environment)
                };
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(block)
                    .when_some(env, |el, e| el.child(env_badge(t, e)))
            }
            (None, false) => header_block(
                t,
                IconName::Stethoscope,
                "No check has run yet",
                "Check a connection from the Connections page or the connection dialog.",
            ),
        });

        if running {
            for title in STAGE_TITLES {
                body = body.child(pending_stage_row(t, title));
            }
        } else if let Some(rep) = &report {
            let tl = tally(&rep.stages);
            body = body.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(status_pill(
                        t,
                        format!("✓ {} passed", tl.passed),
                        SemanticTone::Success,
                    ))
                    .child(status_pill(
                        t,
                        format!(
                            "! {} warning{}",
                            tl.warnings,
                            if tl.warnings == 1 { "" } else { "s" }
                        ),
                        if tl.warnings > 0 {
                            SemanticTone::Warning
                        } else {
                            SemanticTone::Neutral
                        },
                    ))
                    .child(status_pill(
                        t,
                        format!("✕ {} failed", tl.failed),
                        if tl.failed > 0 {
                            SemanticTone::Danger
                        } else {
                            SemanticTone::Neutral
                        },
                    ))
                    .child(status_pill(
                        t,
                        format!("– {} skipped", tl.skipped),
                        SemanticTone::Neutral,
                    )),
            );
            for stage in &rep.stages {
                body = body.child(diagnostic_stage_row(t, stage));
            }
            if !rep.redacted_notes.is_empty() {
                body = body.child(
                    div()
                        .text_size(px(type_scale::CAPTION))
                        .text_color(t.text_secondary)
                        .child(format!(
                            "{} value(s) were redacted from this report.",
                            rep.redacted_notes.len()
                        )),
                );
            }
            if let Some(p) = &self.vm.diagnostics.exported_path {
                body = body.child(state_banner(
                    t,
                    SemanticTone::Success,
                    "Sanitised report exported",
                    format!("Saved redacted JSON to {p}"),
                    None,
                ));
            }
        }

        body.child(self.render_diagnostics_footer(t, report.as_ref(), running, origin, cx))
    }

    fn render_diagnostics_footer(
        &self,
        t: &AstryxTokens,
        report: Option<&DiagnosticReport>,
        running: bool,
        origin: DiagnosticsOrigin,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut left = div().flex().items_center().gap(px(8.0));
        let mut right = div().flex().items_center().gap(px(8.0));

        if origin.from_wizard {
            left = left.child(
                icon_label_button(
                    t,
                    ButtonTone::Ghost,
                    ButtonSize::Medium,
                    IconName::ChevronLeft,
                    "Back to connection",
                    false,
                )
                .id("diag-back")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.modal = Some(ModalKind::ConnectionWizard);
                    cx.notify();
                })),
            );
        }

        if let Some(rep) = report.cloned() {
            let export_rep = rep.clone();
            left = left.child(
                icon_label_button(
                    t,
                    ButtonTone::Secondary,
                    ButtonSize::Medium,
                    IconName::Download,
                    "Export sanitised JSON",
                    false,
                )
                .id("diag-export")
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(dest) = rfd::FileDialog::new()
                        .set_file_name("database-studio-diagnostics.json")
                        .save_file()
                    {
                        match ds_diagnostics::render_sanitized_report(&export_rep) {
                            Ok(json) => match std::fs::write(&dest, json) {
                                Ok(()) => {
                                    this.vm.diagnostics.exported_path =
                                        Some(dest.display().to_string());
                                }
                                Err(e) => {
                                    this.vm.banner_error =
                                        Some((format!("Export failed: {e}"), None));
                                }
                            },
                            Err(e) => {
                                this.vm.banner_error = Some((e.message, e.remediation));
                            }
                        }
                        cx.notify();
                    }
                })),
            );

            let failed = rep.stages.iter().any(|s| s.outcome == StageOutcome::Failed);
            if failed && let Some(agent) = self.vm.ask.resolved_agent() {
                let question = explain_question(&rep.stages);
                right = right.child(
                    icon_label_button(
                        t,
                        ButtonTone::Primary,
                        ButtonSize::Medium,
                        IconName::Sparkles,
                        format!("Ask {} to explain", agent.kind.label()),
                        false,
                    )
                    .id("diag-ask-agent")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.vm.modal = None;
                        this.start_new_thread(window, cx);
                        this.submit_question(Some(question.clone()), window, cx);
                    })),
                );
            }
        } else if !running && let Some(prof) = self.selected_profile().cloned() {
            left = left.child(
                icon_label_button(
                    t,
                    ButtonTone::Secondary,
                    ButtonSize::Medium,
                    IconName::Stethoscope,
                    format!("Check '{}'", prof.name),
                    false,
                )
                .id("diag-run-selected")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.set_global(DiagnosticsOrigin { from_wizard: false });
                    this.run_diagnostics_for_profile(prof.clone(), None, cx);
                })),
            );
        }

        right = right.child(
            soft_button(t, ButtonTone::Secondary, ButtonSize::Medium, "Done", false)
                .id("diag-done")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.modal = None;
                    cx.notify();
                })),
        );

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .pt(px(12.0))
            .border_t_1()
            .border_color(t.border_subtle)
            .child(left)
            .child(right)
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

/// A stage that has not reported yet. No duration or outcome is shown until it does.
fn pending_stage_row(t: &AstryxTokens, title: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .px(px(14.0))
        .py(px(12.0))
        .rounded(px(radii::CONTAINER))
        .bg(t.surface)
        .border_1()
        .border_color(t.border)
        .child(
            div()
                .flex_shrink_0()
                .size(px(24.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(t.surface_raised)
                .text_size(px(type_scale::SMALL))
                .text_color(t.text_secondary)
                .child("○"),
        )
        .child(
            div()
                .flex_1()
                .text_size(px(type_scale::LABEL))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text_primary)
                .child(title.to_string()),
        )
        .child(status_pill(t, "Waiting", SemanticTone::Neutral))
}

fn header_block(t: &AstryxTokens, icon: IconName, title: &str, subtitle: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .size(px(36.0))
                .flex_shrink_0()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(t.surface_raised)
                .child(lucide(icon, 17.0, t.text_secondary)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(type_scale::HEADING_3))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_secondary)
                        .child(subtitle.to_string()),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::{explain_question, tally};
    use ds_domain::{DiagnosticStageKind, DiagnosticStageResult, StageOutcome};

    fn stage(title: &str, outcome: StageOutcome, rem: Option<&str>) -> DiagnosticStageResult {
        DiagnosticStageResult {
            stage: DiagnosticStageKind::NetworkOrTunnel,
            title: title.to_string(),
            outcome,
            duration_ms: 12,
            summary: format!("{title} summary"),
            remediation: rem.map(str::to_string),
        }
    }

    #[test]
    fn tally_counts_each_outcome() {
        let stages = [
            stage("A", StageOutcome::Passed, None),
            stage("B", StageOutcome::Warning, None),
            stage("C", StageOutcome::Failed, Some("fix")),
            stage("D", StageOutcome::Skipped, None),
            stage("E", StageOutcome::Passed, None),
        ];
        let t = tally(&stages);
        assert_eq!((t.passed, t.warnings, t.failed, t.skipped), (2, 1, 1, 1));
    }

    #[test]
    fn question_uses_only_stage_fields() {
        let stages = [
            stage(
                "Network or tunnel",
                StageOutcome::Failed,
                Some("Open port 5432"),
            ),
            stage("TLS verification", StageOutcome::Skipped, None),
        ];
        let q = explain_question(&stages);
        assert!(q.contains("Network or tunnel: failed – Network or tunnel summary"));
        assert!(q.contains("(suggested fix: Open port 5432)"));
        assert!(q.contains("TLS verification: skipped"));
        assert!(!q.contains('\u{2014}'));
    }
}
