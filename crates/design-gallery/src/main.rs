//! Standalone dev-only visual fixture gallery for Astryx Native tokens & components.
//!
//! Governance rule: MUST NOT ship inside the production `.app` bundle.

use ds_design_system::{
    AstryxTokens, SemanticTone, cell_inspector_panel, diagnostic_stage_row, env_badge, keycap,
    section_header, state_banner, status_pill,
};
use ds_domain::{
    DiagnosticStageKind, DiagnosticStageResult, Environment, StageOutcome, ThemeMode, TypedValue,
};
use gpui_kit::component::button::Button;
use gpui_kit::{
    AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _, Window,
    WindowOptions, div, px,
};

struct GalleryApp {
    theme: ThemeMode,
}

impl Render for GalleryApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sys_dark = matches!(window.appearance(), gpui_kit::WindowAppearance::Dark);
        let t = AstryxTokens::resolve(self.theme, sys_dark);

        let sample_stages = [
            DiagnosticStageResult {
                stage: DiagnosticStageKind::HelperAvailability,
                title: "Helper Availability".to_string(),
                outcome: StageOutcome::Passed,
                duration_ms: 14,
                summary: "Verified aws-cli v2 + session-manager-plugin".to_string(),
                remediation: None,
            },
            DiagnosticStageResult {
                stage: DiagnosticStageKind::TlsVerification,
                title: "TLS Verification".to_string(),
                outcome: StageOutcome::Warning,
                duration_ms: 38,
                summary: "Loopback -> Cloud SQL Auth Proxy encrypted channel".to_string(),
                remediation: Some("Verify VPC route for private IP".to_string()),
            },
            DiagnosticStageResult {
                stage: DiagnosticStageKind::DatabaseAuth,
                title: "Database Authentication".to_string(),
                outcome: StageOutcome::Failed,
                duration_ms: 120,
                summary: "PermissionDenied: role 'readonly_user' cannot write".to_string(),
                remediation: Some("Use a separate privileged connection profile.".to_string()),
            },
        ];

        div()
            .flex()
            .flex_col()
            .size_full()
            .p(px(20.0))
            .gap(px(14.0))
            .bg(t.canvas)
            .text_color(t.text_primary)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xl()
                            .child("Astryx Native — Design Gallery (Dev Only)"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                Button::new("gal-light")
                                    .label("Light")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.theme = ThemeMode::Light;
                                        cx.notify();
                                    })),
                            )
                            .child(Button::new("gal-dark").label("Dark").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.theme = ThemeMode::Dark;
                                    cx.notify();
                                },
                            ))),
                    ),
            )
            .child(section_header(&t, "Environment Badges (Never Color Alone)"))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(env_badge(&t, Environment::Local))
                    .child(env_badge(&t, Environment::Dev))
                    .child(env_badge(&t, Environment::Staging))
                    .child(env_badge(&t, Environment::Production)),
            )
            .child(section_header(&t, "Status Pills & Shortcuts"))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(status_pill(&t, "Connected", SemanticTone::Success))
                    .child(status_pill(&t, "Reconnecting", SemanticTone::Warning))
                    .child(status_pill(&t, "TLS Failed", SemanticTone::Danger))
                    .child(keycap(&t, "⌘K"))
                    .child(keycap(&t, "⌘↩")),
            )
            .child(section_header(&t, "State Banners"))
            .child(state_banner(
                &t,
                SemanticTone::Danger,
                "Permission Denied",
                "Production read-only guard blocked DELETE statement.",
                Some("Switch to a separate privileged connection after review.".to_string()),
            ))
            .child(section_header(&t, "Diagnostics Timeline"))
            .children(sample_stages.iter().map(|s| diagnostic_stage_row(&t, s)))
            .child(cell_inspector_panel(
                &t,
                "payload_json",
                &TypedValue::Text(
                    "{\"hello\":\"world\",\"amount\":\"12345678901234567890.05\"}".to_string(),
                ),
            ))
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| GalleryApp {
                    theme: ThemeMode::Light,
                })
            })
            .expect("Failed to open Astryx Native Design Gallery");
        });
}
