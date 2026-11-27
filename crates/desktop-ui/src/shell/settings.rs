//! settings view and behaviour for the Database Studio shell.

use super::*;

impl StudioShell {
    // -------------------------------------------------------------------------
    // Settings & Official Helper Toolchain (UI16)
    // -------------------------------------------------------------------------
    pub(super) fn render_settings(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let s = &self.vm.settings;
        let mut helpers_card =
            card_surface(tokens).child(section_header(tokens, "Official Cloud & Tunnel Helpers"));
        for h in &self.vm.helpers {
            helpers_card = helpers_card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(radii::SM))
                    .bg(tokens.canvas)
                    .border_1()
                    .border_color(tokens.border_subtle)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens.text_primary)
                                    .child(format!("{} ({})", h.display_name, h.helper_id)),
                            )
                            .child(
                                div()
                                    .font_family("SF Mono")
                                    .text_size(px(11.0))
                                    .text_color(tokens.text_muted)
                                    .child(
                                        h.detected_version
                                            .clone()
                                            .unwrap_or_else(|| h.notes.clone()),
                                    ),
                            ),
                    )
                    .child(status_pill(
                        tokens,
                        if h.installed && h.verified {
                            "INSTALLED"
                        } else {
                            "MISSING"
                        },
                        if h.installed && h.verified {
                            SemanticTone::Success
                        } else {
                            SemanticTone::Warning
                        },
                    )),
            );
        }

        div()
            .id("settings-scroll")
            .flex()
            .flex_col()
            .items_center()
            .size_full()
            .p(px(28.0))
            .bg(tokens.canvas)
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_w(px(760.0))
                    .gap(px(16.0))
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.text_primary)
                            .child("Settings"),
                    )
                    .child(
                        card_surface(tokens)
                            .child(section_header(tokens, "Appearance & Density"))
                            .child(
                                div().flex().gap(px(8.0)).children(
                                    [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark]
                                        .into_iter()
                                        .map(|mode| {
                                            let active = s.theme == mode;
                                            div()
                                                .id(SharedString::from(format!("theme-{mode:?}")))
                                                .px(px(12.0))
                                                .py(px(5.0))
                                                .rounded(px(radii::MD))
                                                .cursor_pointer()
                                                .bg(if active {
                                                    tokens.selection
                                                } else {
                                                    tokens.canvas
                                                })
                                                .border_1()
                                                .border_color(if active {
                                                    tokens.accent
                                                } else {
                                                    tokens.border
                                                })
                                                .text_size(px(12.0))
                                                .text_color(if active {
                                                    tokens.accent
                                                } else {
                                                    tokens.text_primary
                                                })
                                                .child(format!("{mode:?}"))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.apply_theme(mode, window, cx);
                                                    },
                                                ))
                                        }),
                                ),
                            )
                            .child(
                                div().flex().gap(px(8.0)).children(
                                    [
                                        UiDensity::Compact,
                                        UiDensity::Comfortable,
                                        UiDensity::Spacious,
                                    ]
                                    .into_iter()
                                    .map(|d| {
                                        let active = s.density == d;
                                        div()
                                            .id(SharedString::from(format!("dens-{d:?}")))
                                            .px(px(12.0))
                                            .py(px(5.0))
                                            .rounded(px(radii::MD))
                                            .cursor_pointer()
                                            .bg(if active {
                                                tokens.selection
                                            } else {
                                                tokens.canvas
                                            })
                                            .border_1()
                                            .border_color(if active {
                                                tokens.accent
                                            } else {
                                                tokens.border
                                            })
                                            .text_size(px(12.0))
                                            .text_color(if active {
                                                tokens.accent
                                            } else {
                                                tokens.text_primary
                                            })
                                            .child(format!("{d:?}"))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.vm.settings.density = d;
                                                let _ = this
                                                    .services
                                                    .repo
                                                    .save_settings(&this.vm.settings);
                                                cx.notify();
                                            }))
                                    }),
                                ),
                            ),
                    )
                    .child(
                        card_surface(tokens)
                            .child(section_header(tokens, "Privacy & Local Storage"))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .child(
                                        Button::new("set-csv-guard")
                                            .small()
                                            .outline()
                                            .label(if s.safe_csv_formula_guard {
                                                "✓ Safe CSV formula guard"
                                            } else {
                                                "Safe CSV formula guard (Off)"
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.vm.settings.safe_csv_formula_guard =
                                                    !this.vm.settings.safe_csv_formula_guard;
                                                let _ = this
                                                    .services
                                                    .repo
                                                    .save_settings(&this.vm.settings);
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("set-purge-drafts")
                                            .small()
                                            .ghost()
                                            .label("Purge Saved SQL Drafts")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let _ = this.services.repo.purge_all_drafts();
                                                this.vm.banner_info =
                                                    Some("Purged saved SQL drafts.".to_string());
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(helpers_card),
            )
    }
}
