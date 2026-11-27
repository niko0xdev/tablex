//! connect view and behaviour for the Database Studio shell.

use super::*;

impl StudioShell {
    // -------------------------------------------------------------------------
    // Polished 4-Step Connection Wizard (UI03 + UI06)
    // -------------------------------------------------------------------------
    pub(super) fn render_connection_wizard(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let w = &self.vm.wizard;

        let pill = |id: SharedString, label: String, active: bool| {
            div()
                .id(id)
                .px(px(11.0))
                .py(px(5.0))
                .rounded(px(radii::MD))
                .cursor_pointer()
                .bg(if active {
                    tokens.selection
                } else {
                    tokens.canvas
                })
                .border_1()
                .border_color(if active { tokens.accent } else { tokens.border })
                .hover(|s| {
                    if active {
                        s
                    } else {
                        s.bg(tokens.surface_hover)
                    }
                })
                .text_size(px(12.0))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active {
                    tokens.accent
                } else {
                    tokens.text_primary
                })
                .child(label)
        };

        let tabs = div()
            .flex()
            .gap(px(4.0))
            .p(px(3.0))
            .rounded(px(radii::LG))
            .bg(tokens.surface_raised)
            .children(
                [
                    (WizardTab::General, "1. General"),
                    (WizardTab::Connectivity, "2. Connectivity"),
                    (WizardTab::Authentication, "3. Authentication"),
                    (WizardTab::Advanced, "4. Advanced & Safety"),
                ]
                .into_iter()
                .map(|(tab_enum, label)| {
                    let active = w.tab == tab_enum;
                    div()
                        .id(SharedString::from(format!("wtab-{tab_enum:?}")))
                        .flex_1()
                        .flex()
                        .justify_center()
                        .py(px(6.0))
                        .rounded(px(radii::MD))
                        .cursor_pointer()
                        .bg(if active {
                            tokens.canvas
                        } else {
                            gpui_kit::transparent_black()
                        })
                        .text_size(px(12.0))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            tokens.text_primary
                        } else {
                            tokens.text_secondary
                        })
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.vm.wizard.tab = tab_enum;
                            cx.notify();
                        }))
                }),
            );

        let mut card = card_surface(tokens);
        match w.tab {
            WizardTab::General => {
                card = card
                    .child(section_header(tokens, "Database Engine"))
                    .child(
                        div().flex().gap(px(8.0)).children(
                            [
                                EngineKind::Postgres,
                                EngineKind::Sqlite,
                                EngineKind::Mysql,
                                EngineKind::MariaDb,
                            ]
                            .into_iter()
                            .map(|eng| {
                                pill(
                                    SharedString::from(format!("eng-{eng:?}")),
                                    eng.display_name().to_string(),
                                    w.engine == eng,
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.vm.wizard.engine = eng;
                                        if let Some(p) = eng.default_port() {
                                            this.wiz_port.update(cx, |i, cx| {
                                                i.set_value(p.to_string(), window, cx);
                                            });
                                        }
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(section_header(tokens, "Environment"))
                    .child(
                        div().flex().gap(px(8.0)).children(
                            [
                                Environment::Local,
                                Environment::Dev,
                                Environment::Staging,
                                Environment::Production,
                            ]
                            .into_iter()
                            .map(|env| {
                                pill(
                                    SharedString::from(format!("env-{env:?}")),
                                    env.label().to_string(),
                                    w.environment == env,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.vm.wizard.environment = env;
                                        if env.is_production() {
                                            this.vm.wizard.readonly = true;
                                            this.vm.wizard.history_save_sql = false;
                                        }
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(section_header(tokens, "Connection Name"))
                    .child(Input::new(&self.wiz_name).small());

                if w.engine.is_file_based() {
                    card = card
                        .child(section_header(tokens, "SQLite File Path"))
                        .child(Input::new(&self.wiz_sqlite).small());
                } else {
                    card = card
                        .child(section_header(tokens, "Host, Port & Database"))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .child(div().flex_1().child(Input::new(&self.wiz_host).small()))
                                .child(div().w(px(100.0)).child(Input::new(&self.wiz_port).small()))
                                .child(div().w(px(180.0)).child(Input::new(&self.wiz_db).small())),
                        );
                }
            }
            WizardTab::Connectivity => {
                card = card
                    .child(section_header(tokens, "Network Transport / Cloud Tunnel"))
                    .child(div().flex().flex_wrap().gap(px(8.0)).children(
                        TransportKindChoice::ALL.iter().copied().map(|tk| {
                            pill(
                                SharedString::from(format!("tk-{tk:?}")),
                                tk.label().to_string(),
                                w.transport_kind == tk,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.vm.wizard.transport_kind = tk;
                                    cx.notify();
                                },
                            ))
                        }),
                    ))
                    .child(section_header(
                        tokens,
                        "Tunnel Target / Bastion / Instance Connection Name",
                    ))
                    .child(Input::new(&self.wiz_transport_target).small());
            }
            WizardTab::Authentication => {
                card = card
                    .child(section_header(tokens, "Authentication Method"))
                    .child(
                        div().flex().flex_wrap().gap(px(8.0)).children(
                            [
                                AuthMethod::None,
                                AuthMethod::Password,
                                AuthMethod::AwsRdsIam,
                                AuthMethod::GcpCloudSqlIam,
                                AuthMethod::AzureEntra,
                            ]
                            .into_iter()
                            .map(|am| {
                                pill(
                                    SharedString::from(format!("am-{am:?}")),
                                    am.display_name().to_string(),
                                    w.auth_method == am,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.vm.wizard.auth_method = am;
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(section_header(tokens, "Credentials"))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(div().flex_1().child(Input::new(&self.wiz_user).small()))
                            .child(div().flex_1().child(Input::new(&self.wiz_pass).small())),
                    )
                    .child(
                        pill(
                            "wiz-remember-toggle".into(),
                            if w.remember_secret {
                                "✓ Remember password in macOS Keychain".to_string()
                            } else {
                                "Remember password in macOS Keychain (off: session-only memory)"
                                    .to_string()
                            },
                            w.remember_secret,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.vm.wizard.remember_secret = !this.vm.wizard.remember_secret;
                            cx.notify();
                        })),
                    );
            }
            WizardTab::Advanced => {
                card = card
                    .child(section_header(tokens, "TLS Verification Policy"))
                    .child(
                        div().flex().flex_wrap().gap(px(8.0)).children(
                            [
                                TlsMode::VerifyFull,
                                TlsMode::VerifyCa,
                                TlsMode::Require,
                                TlsMode::Disable,
                            ]
                            .into_iter()
                            .map(|tm| {
                                pill(
                                    SharedString::from(format!("tls-{tm:?}")),
                                    tm.status_label().to_string(),
                                    w.tls_mode == tm,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.vm.wizard.tls_mode = tm;
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(section_header(tokens, "Safety & Privacy"))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(
                                pill(
                                    "wiz-ro-toggle".into(),
                                    if w.readonly {
                                        "✓ Enforced Read-Only Mode".to_string()
                                    } else {
                                        "Enforced Read-Only Mode (Off)".to_string()
                                    },
                                    w.readonly,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.vm.wizard.readonly = !this.vm.wizard.readonly;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill(
                                    "wiz-hist-toggle".into(),
                                    if w.history_save_sql {
                                        "✓ Save SQL in Local History".to_string()
                                    } else {
                                        "Omit SQL from Local History (Prod Default)".to_string()
                                    },
                                    w.history_save_sql,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.vm.wizard.history_save_sql =
                                            !this.vm.wizard.history_save_sql;
                                        cx.notify();
                                    },
                                )),
                            ),
                    );
            }
        }

        div()
            .id("wizard-scroll")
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
                    .max_w(px(740.0))
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(18.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(tokens.text_primary)
                                            .child("New Connection Profile"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(tokens.text_secondary)
                                            .child("Test connection runs 7-stage diagnostics without saving credentials."),
                                    ),
                            )
                            .child(
                                Button::new("wiz-cancel")
                                    .small()
                                    .ghost()
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.vm.route = Some(AppRoute::Workspace);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(tabs)
                    .child(card)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pt(px(4.0))
                            .child(
                                Button::new("wiz-test")
                                    .small()
                                    .outline()
                                    .label("Test Connection")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sync_wizard_from_inputs(cx);
                                        let prof = this.vm.wizard.to_profile();
                                        let sec = if this.vm.wizard.password.is_empty() {
                                            None
                                        } else {
                                            Some(SecretString::new(this.vm.wizard.password.clone()))
                                        };
                                        this.run_diagnostics_for_profile(prof, sec, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .child(
                                        Button::new("wiz-save")
                                            .small()
                                            .outline()
                                            .label("Save Profile")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_wizard_profile(false, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("wiz-save-connect")
                                            .small()
                                            .primary()
                                            .label("Save & Connect")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_wizard_profile(true, cx);
                                            })),
                                    ),
                            ),
                    ),
            )
    }

    /// The connection wizard presented as a dialog above the current page.
    pub(super) fn render_connection_dialog(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = self.render_connection_wizard(tokens, cx).into_any_element();
        super::ask::dialog_frame(
            tokens,
            if self.vm.wizard.editing_id.is_some() {
                "Edit connection"
            } else {
                "New connection"
            },
            780.0,
            content,
            div(),
            cx,
        )
        .into_any_element()
    }
}
