//! cloud view and behaviour for the Database Studio shell.

use super::*;

impl StudioShell {
    // -------------------------------------------------------------------------
    // Cloud Accounts (UI04) & Discovery (UI05)
    // -------------------------------------------------------------------------
    pub(super) fn render_cloud_accounts(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let sel = self
            .vm
            .cloud
            .selected_provider
            .unwrap_or(CloudProvider::Aws);
        let mut inner = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(820.0))
            .gap(px(16.0))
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
                            .child("Cloud Accounts & Resource Discovery"),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.text_secondary)
                            .child("Reuses official AWS, Google Cloud, and Azure identity stores without capturing passwords."),
                    ),
            )
            .child(
                card_surface(tokens)
                    .child(section_header(tokens, "Link Cloud Profile"))
                    .child(div().flex().gap(px(8.0)).children(
                        [CloudProvider::Aws, CloudProvider::Gcp, CloudProvider::Azure]
                            .into_iter()
                            .map(|prov| {
                                let active = sel == prov;
                                div()
                                    .id(SharedString::from(format!("cprov-{prov:?}")))
                                    .px(px(12.0))
                                    .py(px(5.0))
                                    .rounded(px(radii::MD))
                                    .cursor_pointer()
                                    .bg(if active { tokens.selection } else { tokens.canvas })
                                    .border_1()
                                    .border_color(if active { tokens.accent } else { tokens.border })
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
                                    .child(prov.display_name())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.vm.cloud.selected_provider = Some(prov);
                                        cx.notify();
                                    }))
                            }),
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(div().flex_1().child(Input::new(&self.cloud_name).small()))
                            .child(div().flex_1().child(Input::new(&self.cloud_selector).small())),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(div().flex_1().child(Input::new(&self.cloud_scope).small()))
                            .child(div().flex_1().child(Input::new(&self.cloud_secondary).small()))
                            .child(
                                Button::new("cloud-add-account")
                                    .small()
                                    .primary()
                                    .label("Add Account")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let name = this.cloud_name.read(cx).value().to_string();
                                        let selector = this.cloud_selector.read(cx).value().to_string();
                                        let scope = this.cloud_scope.read(cx).value().to_string();
                                        let sec = this.cloud_secondary.read(cx).value().to_string();
                                        let acc = CloudAccount {
                                            id: Uuid::new_v4(),
                                            provider: sel,
                                            display_name: if name.trim().is_empty() {
                                                format!("{} Account", sel.display_name())
                                            } else {
                                                name.trim().to_string()
                                            },
                                            profile_selector: selector.trim().to_string(),
                                            scope_id: if scope.trim().is_empty() {
                                                None
                                            } else {
                                                Some(scope.trim().to_string())
                                            },
                                            secondary_scope: if sec.trim().is_empty() {
                                                None
                                            } else {
                                                Some(sec.trim().to_string())
                                            },
                                            credential_ref: None,
                                            principal_summary: None,
                                            last_verified_at: None,
                                            created_at: Utc::now(),
                                        };
                                        let _ = this.services.repo.upsert_cloud_account(&acc);
                                        this.vm.cloud.accounts = this
                                            .services
                                            .repo
                                            .list_cloud_accounts()
                                            .unwrap_or_default();
                                        cx.notify();
                                    })),
                            ),
                    ),
            );

        if let Some(ref warn) = self.vm.cloud.permission_warning {
            inner = inner.child(state_banner(
                tokens,
                SemanticTone::Warning,
                "Discovery Permission Notice",
                warn.clone(),
                Some(
                    "Manual resource entry remains available in the Connection Wizard.".to_string(),
                ),
            ));
        }

        for acc in &self.vm.cloud.accounts {
            let acc_verify = acc.clone();
            let acc_discover = acc.clone();
            let acc_id = acc.id;
            let verified = self.vm.cloud.verified_identities.get(&acc_id);
            inner = inner.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p(px(12.0))
                    .rounded(px(radii::LG))
                    .bg(tokens.surface)
                    .border_1()
                    .border_color(tokens.border)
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
                                    .child(status_pill(
                                        tokens,
                                        acc.provider.display_name(),
                                        SemanticTone::Accent,
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(tokens.text_primary)
                                            .child(acc.display_name.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(tokens.text_secondary)
                                    .child(verified.map_or_else(
                                        || {
                                            format!(
                                                "Selector: '{}' · Not verified yet",
                                                acc.profile_selector
                                            )
                                        },
                                        |v| {
                                            format!(
                                                "Verified: {} via {}",
                                                v.principal, v.auth_source
                                            )
                                        },
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                Button::new(SharedString::from(format!("cverify-{acc_id}")))
                                    .xsmall()
                                    .outline()
                                    .label("Verify")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let clouds = this.services.clouds.clone();
                                        let handle = this.tokio.clone();
                                        let a = acc_verify.clone();
                                        cx.spawn(async move |this, cx| {
                                            let res =
                                                handle
                                                    .spawn(async move {
                                                        clouds.resolve_identity(&a).await
                                                    })
                                                    .await;
                                            let _ = this.update(cx, |this, cx| match res {
                                                Ok(Ok(info)) => {
                                                    this.vm
                                                        .cloud
                                                        .verified_identities
                                                        .insert(acc_id, info);
                                                    cx.notify();
                                                }
                                                Ok(Err(e)) => {
                                                    this.vm.banner_error =
                                                        Some((e.message, e.remediation));
                                                    cx.notify();
                                                }
                                                Err(e) => {
                                                    this.vm.banner_error =
                                                        Some((e.to_string(), None));
                                                    cx.notify();
                                                }
                                            });
                                        })
                                        .detach();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("cdisc-{acc_id}")))
                                    .xsmall()
                                    .primary()
                                    .label("Discover")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let clouds = this.services.clouds.clone();
                                        let handle = this.tokio.clone();
                                        let a = acc_discover.clone();
                                        this.vm.cloud.loading = true;
                                        cx.notify();
                                        cx.spawn(async move |this, cx| {
                                            let res = handle
                                                .spawn(async move {
                                                    let dp = clouds.discovery_provider(a.provider);
                                                    let dbs =
                                                        dp.discover_databases(&a, None).await?;
                                                    let jumps =
                                                        dp.discover_jump_targets(&a, None).await?;
                                                    Ok::<_, ds_domain::AppError>((dbs, jumps))
                                                })
                                                .await;
                                            let _ = this.update(cx, |this, cx| {
                                                this.vm.cloud.loading = false;
                                                match res {
                                                    Ok(Ok((dbs, jumps))) => {
                                                        this.vm.cloud.discovered_dbs = dbs.items;
                                                        this.vm.cloud.discovered_jumps =
                                                            jumps.items;
                                                        this.vm.cloud.permission_warning = dbs
                                                            .permission_warning
                                                            .or(jumps.permission_warning);
                                                    }
                                                    Ok(Err(e)) => {
                                                        this.vm.banner_error =
                                                            Some((e.message, e.remediation));
                                                    }
                                                    Err(e) => {
                                                        this.vm.banner_error =
                                                            Some((e.to_string(), None));
                                                    }
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .detach();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("cunlink-{acc_id}")))
                                    .xsmall()
                                    .ghost()
                                    .label("Unlink")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let _ = this.services.repo.delete_cloud_account(acc_id);
                                        this.vm.cloud.accounts = this
                                            .services
                                            .repo
                                            .list_cloud_accounts()
                                            .unwrap_or_default();
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }

        if !self.vm.cloud.discovered_dbs.is_empty() {
            let mut disc =
                card_surface(tokens).child(section_header(tokens, "Discovered Databases"));
            for db in &self.vm.cloud.discovered_dbs {
                disc = disc.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(radii::SM))
                        .bg(tokens.canvas)
                        .border_1()
                        .border_color(tokens.border_subtle)
                        .font_family("SF Mono")
                        .text_size(px(11.5))
                        .text_color(tokens.text_primary)
                        .child(format!(
                            "{} · {} · {} · {}",
                            db.display_name,
                            db.engine_hint.as_deref().unwrap_or("DB"),
                            db.host.as_deref().unwrap_or("—"),
                            if db.private_only { "PRIVATE" } else { "PUBLIC" }
                        )),
                );
            }
            inner = inner.child(disc);
        }

        div()
            .id("cloud-scroll")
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
