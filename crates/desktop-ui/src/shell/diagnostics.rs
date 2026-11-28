//! Connection check dialog: the seven staged diagnostics, a tally, sanitised export, and an
//! optional hand-off to the local agent when a stage fails.

use super::cloud::route_line;
use super::data::{page_button, tint_pill};
use super::explorer::env_pill;
use super::*;
use ds_design_system::{ButtonTone, sizes, type_scale};
use ds_domain::{DiagnosticStageKind, DiagnosticStageResult, StageOutcome};
use gpui_kit::{Div, Global, Hsla};
// The shell imports the design-system stage row for this dialog; the dialog now draws the
// canvas list rows locally (`stage_row`), so the shared import is acknowledged here.
#[allow(unused_imports)]
use super::diagnostic_stage_row as _;

/// Where the open connection check was started from.
#[derive(Default, Clone, Copy)]
pub(super) struct DiagnosticsOrigin {
    /// True when started from the connection dialog, so the user can go back to it.
    pub from_wizard: bool,
}

impl Global for DiagnosticsOrigin {}

/// The profile the open check runs against (a saved profile or the dialog draft).
#[derive(Default, Clone)]
pub(super) struct DiagnosticsTarget(pub Option<ConnectionProfile>);

impl Global for DiagnosticsTarget {}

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
    let failed = stages.iter().any(|s| s.outcome == StageOutcome::Failed);
    let mut q = String::from(if failed {
        "My database connection check failed. Explain the most likely cause and the steps to fix it. Stage results:\n"
    } else {
        "Explain what my database connection check verified and anything worth improving. Stage results:\n"
    });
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

/// Duration as the check reports it: milliseconds below a second, then seconds.
fn duration_label(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms as f64 / 1_000.0)
    }
}

/// Look of a stage: dot symbol, pill label, tint, and text colour.
fn stage_look(t: &AstryxTokens, outcome: StageOutcome) -> (&'static str, &'static str, Hsla, Hsla) {
    match outcome {
        StageOutcome::Passed => ("\u{2713}", "\u{2713} Pass", t.success_bg, t.success),
        StageOutcome::Warning => ("!", "! Warn", t.warning_bg, t.warning),
        StageOutcome::Failed => ("\u{2715}", "\u{2715} Fail", t.danger_bg, t.danger),
        StageOutcome::Skipped => (
            "\u{2013}",
            "\u{2013} Skip",
            t.surface_raised,
            t.text_secondary,
        ),
        StageOutcome::Running => ("", "Running", t.info_bg, t.info),
        StageOutcome::Pending => (
            "",
            "\u{25cb} Pending",
            gpui_kit::transparent_black(),
            t.text_muted,
        ),
    }
}

/// One stage row: status dot, numbered title with its pill, detail, duration, and for a
/// failure the remediation with a way back to the setting.
fn stage_row(
    t: &AstryxTokens,
    n: usize,
    title: &str,
    outcome: StageOutcome,
    detail: String,
    time: String,
    first: bool,
) -> Div {
    let (sym, label, bg, fg) = stage_look(t, outcome);
    let quiet = matches!(outcome, StageOutcome::Pending | StageOutcome::Skipped);
    let dot = div()
        .flex_shrink_0()
        .size(px(24.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(type_scale::SMALL))
        .font_weight(FontWeight::BOLD)
        .text_color(fg)
        .map(|el| match outcome {
            StageOutcome::Pending => el.border_1().border_dashed().border_color(t.border_strong),
            StageOutcome::Running => el.bg(bg).child(lucide(IconName::LoaderCircle, 13.0, fg)),
            _ => el.bg(bg).child(sym),
        });
    let pill = tint_pill(label, bg, fg, 11.5, 20.0, 8.0)
        .when(outcome == StageOutcome::Pending, |el| {
            el.border_1().border_color(t.border)
        });
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .px(px(4.0))
        .py(px(10.0))
        .when(!first, |el| el.border_t_1().border_color(t.border_subtle))
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(12.0))
                .child(dot)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(type_scale::BODY))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if quiet {
                                            t.text_secondary
                                        } else {
                                            t.text_primary
                                        })
                                        .child(format!("{n}. {title}")),
                                )
                                .child(pill),
                        )
                        .child(
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(type_scale::CODE))
                                .line_height(px(18.0))
                                .text_color(t.text_secondary)
                                .child(detail),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .min_w(px(52.0))
                        .flex()
                        .justify_end()
                        .font_family(type_scale::MONO_FAMILY)
                        .text_size(px(type_scale::CODE))
                        .line_height(px(20.0))
                        .text_color(t.text_secondary)
                        .child(time),
                ),
        )
}

impl StudioShell {
    pub(super) fn render_diagnostics(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens;
        let running = self.vm.diagnostics.running;
        let report = self.vm.diagnostics.report.clone();
        let target = cx
            .try_global::<DiagnosticsTarget>()
            .and_then(|d| d.0.clone());

        // Subtitle: profile name, environment, engine, and route.
        let name = report
            .as_ref()
            .map(|r| r.profile_name.clone())
            .or_else(|| target.as_ref().map(|p| p.name.clone()));
        let env = target.as_ref().map(|p| p.environment).or_else(|| {
            report.as_ref().and_then(|r| {
                self.vm
                    .profiles
                    .iter()
                    .find(|p| p.name == r.profile_name)
                    .map(|p| p.environment)
            })
        });
        let route = match (&target, &report) {
            (Some(p), _) => format!("{} \u{00b7} {}", p.engine.display_name(), route_line(p)),
            (None, Some(r)) => format!("{} \u{00b7} {}", r.engine, r.transport_summary),
            (None, None) => String::new(),
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .pt(px(4.0))
            .pb(px(16.0))
            .child(
                div()
                    .mt(px(-12.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(type_scale::CODE))
                    .line_height(px(18.0))
                    .text_color(t.text_secondary)
                    .children(name.clone().map(|n| {
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child(n)
                    }))
                    .children(env.map(|e| env_pill(t, e).h(px(18.0)).px(px(7.0))))
                    .child(route),
            );

        // Summary line.
        let summary = match (&report, running) {
            (_, true) => Some((
                t.info_bg,
                t.info,
                "Checking connection\u{2026}".to_string(),
                " This can take up to a minute for cloud routes.".to_string(),
                None,
            )),
            (Some(rep), false) => {
                let tl = tally(&rep.stages);
                let total_ms: u64 = rep.stages.iter().map(|s| s.duration_ms).sum();
                let when = rep
                    .generated_at
                    .with_timezone(&chrono::Local)
                    .format("%d/%m/%Y %H:%M")
                    .to_string();
                let failed_at = rep
                    .stages
                    .iter()
                    .find(|s| s.outcome == StageOutcome::Failed);
                Some(match failed_at {
                    Some(f) => (
                        t.danger_bg,
                        t.danger,
                        format!("\u{2715} Failed at {}.", f.title),
                        if tl.skipped > 0 {
                            " The later stages were skipped, so nothing signed in.".to_string()
                        } else {
                            String::new()
                        },
                        Some(when),
                    ),
                    None if tl.warnings > 0 => (
                        t.warning_bg,
                        t.warning,
                        format!(
                            "! Passed with {} warning{}",
                            tl.warnings,
                            if tl.warnings == 1 { "" } else { "s" }
                        ),
                        format!(" in {}.", duration_label(total_ms)),
                        Some(when),
                    ),
                    None => (
                        t.success_bg,
                        t.success,
                        format!(
                            "\u{2713} All {} checks passed",
                            if tl.passed == 7 {
                                "seven".to_string()
                            } else {
                                tl.passed.to_string()
                            }
                        ),
                        format!(
                            " in {}. {} is ready to connect.",
                            duration_label(total_ms),
                            rep.profile_name
                        ),
                        Some(when),
                    ),
                })
            }
            (None, false) => None,
        };
        if let Some((bg, fg, strong, rest, when)) = summary {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(bg)
                    .text_color(fg)
                    .when(running, |el| {
                        el.child(lucide(IconName::LoaderCircle, 16.0, fg))
                    })
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_wrap()
                            .text_size(px(type_scale::CODE))
                            .line_height(px(18.0))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(strong))
                            .child(rest.replace(' ', "\u{00a0}")),
                    )
                    .children(when.map(|w| {
                        div()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::SMALL))
                            .child(w)
                    })),
            );
        }

        // Stages.
        let mut list = div().flex().flex_col();
        if running {
            for (i, title) in STAGE_TITLES.into_iter().enumerate() {
                list = list.child(stage_row(
                    t,
                    i + 1,
                    title,
                    StageOutcome::Pending,
                    "Waiting for the result".to_string(),
                    "\u{2013}".to_string(),
                    i == 0,
                ));
            }
        } else if let Some(rep) = &report {
            let from_wizard = cx
                .try_global::<DiagnosticsOrigin>()
                .is_some_and(|o| o.from_wizard);
            for (i, stage) in rep.stages.iter().enumerate() {
                let time = match stage.outcome {
                    StageOutcome::Skipped | StageOutcome::Pending => "\u{2013}".to_string(),
                    _ => duration_label(stage.duration_ms),
                };
                let mut row = stage_row(
                    t,
                    i + 1,
                    &stage.title,
                    stage.outcome,
                    stage.summary.clone(),
                    time,
                    i == 0,
                );
                if stage.outcome == StageOutcome::Failed {
                    let tls = stage.stage == DiagnosticStageKind::TlsVerification;
                    let profile = target.clone();
                    row = row.child(
                        div()
                            .ml(px(36.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .px(px(12.0))
                            .py(px(10.0))
                            .rounded(px(radii::ELEMENT))
                            .bg(t.danger_bg)
                            .child(
                                div()
                                    .text_size(px(type_scale::SMALL))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.danger)
                                    .child("What to do"),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::CODE))
                                    .line_height(px(18.0))
                                    .text_color(t.text_primary)
                                    .child(stage.remediation.clone().unwrap_or_else(|| {
                                        "Check the connection settings for this stage, then run the check again."
                                            .to_string()
                                    })),
                            )
                            .child(
                                page_button(
                                    t,
                                    ButtonTone::Secondary,
                                    None,
                                    if tls {
                                        "Open Advanced & safety \u{203a} TLS"
                                    } else {
                                        "Edit connection"
                                    },
                                    sizes::ELEMENT_SM,
                                    false,
                                )
                                .mt(px(4.0))
                                .self_start()
                                .bg(t.surface)
                                .id(SharedString::from(format!("diag-fix-{i}")))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if !from_wizard && let Some(p) = profile.clone() {
                                        this.open_wizard_for_profile(&p, window, cx);
                                    }
                                    if tls {
                                        this.vm.wizard.tab = WizardTab::Advanced;
                                    }
                                    this.vm.modal = Some(ModalKind::ConnectionWizard);
                                    cx.notify();
                                })),
                            ),
                    );
                }
                list = list.child(row);
            }
            if !rep.redacted_notes.is_empty() {
                list = list.child(
                    div()
                        .pt(px(6.0))
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_muted)
                        .child(format!(
                            "{} value{} redacted from this report.",
                            rep.redacted_notes.len(),
                            if rep.redacted_notes.len() == 1 {
                                " was"
                            } else {
                                "s were"
                            }
                        )),
                );
            }
        } else {
            list = list.child(
                div()
                    .py(px(12.0))
                    .text_size(px(type_scale::CODE))
                    .text_color(t.text_secondary)
                    .child("No check has run yet. Check a connection from the Connections page or the connection dialog."),
            );
        }
        body.child(list)
    }

    fn render_diagnostics_footer(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> Div {
        let running = self.vm.diagnostics.running;
        let report = self.vm.diagnostics.report.clone();
        let from_wizard = cx
            .try_global::<DiagnosticsOrigin>()
            .is_some_and(|o| o.from_wizard);
        let target = cx
            .try_global::<DiagnosticsTarget>()
            .and_then(|d| d.0.clone());
        let agent = self.vm.ask.resolved_agent().map(|a| a.kind);

        let export = {
            let rep = report.clone();
            page_button(
                t,
                ButtonTone::Secondary,
                Some(IconName::Download),
                "Export sanitised JSON",
                sizes::ELEMENT_MD,
                running || report.is_none(),
            )
            .text_size(px(type_scale::BODY))
            .id("diag-export")
            .when_some(rep.filter(|_| !running), |el, rep| {
                el.on_click(cx.listener(move |this, _, _, cx| {
                    let file = format!(
                        "check-{}-{}.json",
                        rep.profile_name
                            .chars()
                            .map(|c| if c.is_ascii_alphanumeric() || c == '-' {
                                c
                            } else {
                                '-'
                            })
                            .collect::<String>(),
                        rep.generated_at
                            .with_timezone(&chrono::Local)
                            .format("%d-%m-%Y")
                    );
                    if let Some(dest) = rfd::FileDialog::new().set_file_name(&file).save_file() {
                        match ds_diagnostics::render_sanitized_report(&rep) {
                            Ok(json) => match std::fs::write(&dest, json) {
                                Ok(()) => {
                                    let name = dest
                                        .file_name()
                                        .map(|n| n.to_string_lossy().to_string())
                                        .unwrap_or(file.clone());
                                    this.vm.diagnostics.exported_path =
                                        Some(dest.display().to_string());
                                    this.vm.banner_info =
                                        Some(format!("Saved {name} \u{2013} secrets removed"));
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
                }))
            })
        };

        let ask = {
            let question = report.as_ref().map(|r| explain_question(&r.stages));
            let enabled = !running && question.is_some() && agent.is_some();
            page_button(
                t,
                ButtonTone::Secondary,
                Some(IconName::Sparkle),
                "Ask the agent to explain",
                sizes::ELEMENT_MD,
                !enabled,
            )
            .text_size(px(type_scale::BODY))
            .id("diag-ask-agent")
            .when_some(question.filter(|_| enabled), |el, q| {
                el.on_click(cx.listener(move |this, _, window, cx| {
                    this.vm.modal = None;
                    this.start_new_thread(window, cx);
                    this.submit_question(Some(q.clone()), window, cx);
                }))
            })
        };

        let run_again = page_button(
            t,
            ButtonTone::Primary,
            Some(if running {
                IconName::LoaderCircle
            } else {
                IconName::RefreshCw
            }),
            if running {
                "Running\u{2026}"
            } else {
                "Run again"
            },
            sizes::ELEMENT_MD,
            running || (target.is_none() && !from_wizard),
        )
        .px(px(14.0))
        .text_size(px(type_scale::BODY))
        .id("diag-run-again")
        .when(!running, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| {
                if from_wizard {
                    this.wizard_check_connection(cx);
                } else if let Some(p) = target.clone() {
                    this.run_diagnostics_for_profile(p, None, cx);
                }
            }))
        });

        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .pt(px(12.0))
            .border_t_1()
            .border_color(t.border_subtle)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .when(from_wizard, |el| {
                        el.child(
                            page_button(
                                t,
                                ButtonTone::Ghost,
                                Some(IconName::ChevronLeft),
                                "Back",
                                sizes::ELEMENT_MD,
                                false,
                            )
                            .text_size(px(type_scale::BODY))
                            .id("diag-back")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.modal = Some(ModalKind::ConnectionWizard);
                                cx.notify();
                            })),
                        )
                    })
                    .child(export)
                    .child(div().flex_1())
                    .child(ask)
                    .child(
                        page_button(t, ButtonTone::Ghost, None, "Close", sizes::ELEMENT_MD, false)
                            .text_size(px(type_scale::BODY))
                            .text_color(t.text_secondary)
                            .id("diag-done")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.modal = None;
                                cx.notify();
                            })),
                    )
                    .child(run_again),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .text_size(px(type_scale::SMALL))
                    .line_height(px(16.0))
                    .text_color(t.text_muted)
                    .child("The agent receives the stage summaries only: no host secrets, passwords, keys, or result rows."),
            )
    }

    /// Staged diagnostics presented as a dialog above the current page.
    pub(super) fn render_diagnostics_dialog(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = self.render_diagnostics(tokens, cx).into_any_element();
        let footer = self
            .render_diagnostics_footer(tokens, cx)
            .into_any_element();
        super::ask::dialog_frame(tokens, "Connection check", 700.0, content, footer, cx)
            .into_any_element()
    }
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
