//! "Find a database in the cloud" dialog: choose a provider and a linked account, verify the
//! CLI sign-in, list databases and jump hosts, and pick one to prefill the connection dialog.
//! Nothing is saved until the user saves the connection.

use super::cloud::{
    AccountState, ConnectionsUi, PickedResource, auth_source_label, draft_from_database,
    draft_from_jump, expired_sign_in_banner, manual_resource_draft, provider_short, resource_row,
};
use super::settings::{icon_label_button, select_pill};
use super::*;
use ds_design_system::{ButtonSize, ButtonTone, soft_button, type_scale};
use ds_domain::{DiscoveredResource, DiscoveredResourceKind};
use gpui_kit::Div;

const PROVIDERS: [CloudProvider; 3] =
    [CloudProvider::Aws, CloudProvider::Gcp, CloudProvider::Azure];

/// The account the dialog should show for `provider`: the remembered choice when it still
/// exists and belongs to that provider, else the account the last discovery used, else the
/// first linked account of that provider.
fn pick_account(
    accounts: &[CloudAccount],
    provider: CloudProvider,
    remembered: Option<Uuid>,
    discovery: Option<Uuid>,
) -> Option<Uuid> {
    let of_provider = |id: Option<Uuid>| {
        id.filter(|id| {
            accounts
                .iter()
                .any(|a| a.id == *id && a.provider == provider)
        })
    };
    of_provider(remembered)
        .or_else(|| of_provider(discovery))
        .or_else(|| {
            accounts
                .iter()
                .find(|a| a.provider == provider)
                .map(|a| a.id)
        })
}

/// One-line endpoint summary for a discovered database.
fn database_detail(r: &DiscoveredResource) -> String {
    format!(
        "{} · {} · {}",
        r.engine_hint.as_deref().unwrap_or("Database"),
        match (&r.host, r.port) {
            (Some(h), Some(p)) => format!("{h}:{p}"),
            (Some(h), None) => h.clone(),
            _ => "No endpoint listed".to_string(),
        },
        r.region_or_zone.as_deref().unwrap_or("Region not listed")
    )
}

fn jump_detail(r: &DiscoveredResource) -> String {
    let kind = match r.resource_kind {
        DiscoveredResourceKind::SsmManagedNode => "SSM managed node",
        DiscoveredResourceKind::BastionOrJumpHost => "Bastion or jump host",
        DiscoveredResourceKind::DatabaseInstance | DiscoveredResourceKind::DatabaseCluster => {
            "Database"
        }
    };
    format!(
        "{kind} · {} · {}",
        r.resource_id,
        r.region_or_zone.as_deref().unwrap_or("Region not listed")
    )
}

/// Radio indicator: a filled ring when selected. Selection is also shown by the row tint.
fn radio(t: &AstryxTokens, selected: bool) -> AnyElement {
    div()
        .flex_shrink_0()
        .size(px(16.0))
        .rounded_full()
        .when(selected, |el| el.border(px(5.0)).border_color(t.focus_ring))
        .when(!selected, |el| el.border_1().border_color(t.border_strong))
        .into_any_element()
}

impl StudioShell {
    /// Opens the cloud dialog on the current provider and the most relevant linked account.
    pub(super) fn open_cloud_picker(&mut self, cx: &mut Context<Self>) {
        let ui = cx.default_global::<ConnectionsUi>();
        let remembered = ui
            .picker_account
            .or(ui.discovery_account)
            .and_then(|id| self.vm.cloud.accounts.iter().find(|a| a.id == id))
            .map(|a| (a.id, a.provider));
        let provider = remembered
            .map(|(_, p)| p)
            .or(self.vm.cloud.selected_provider)
            .unwrap_or(CloudProvider::Aws);
        self.vm.cloud.selected_provider = Some(provider);
        ui.picker_account = pick_account(
            &self.vm.cloud.accounts,
            provider,
            remembered.map(|(id, _)| id),
            ui.discovery_account,
        );
        self.vm.show_command_palette = false;
        self.vm.modal = Some(ModalKind::CloudPicker);
        cx.notify();
    }

    pub(super) fn render_cloud_picker(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = tokens;
        let ui = cx
            .try_global::<ConnectionsUi>()
            .cloned()
            .unwrap_or_default();
        let provider = self
            .vm
            .cloud
            .selected_provider
            .unwrap_or(CloudProvider::Aws);
        let account = ui
            .picker_account
            .and_then(|id| self.vm.cloud.accounts.iter().find(|a| a.id == id))
            .filter(|a| a.provider == provider)
            .cloned();
        let state = account.as_ref().map(|a| self.account_state(&ui, a));
        let expired = matches!(state, Some(AccountState::Expired(_)));
        let results_are_for_account =
            account.is_some() && ui.discovery_account == account.as_ref().map(|a| a.id);

        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                div()
                    .text_size(px(type_scale::SMALL))
                    .line_height(px(18.0))
                    .text_color(t.text_secondary)
                    .child("Reuses the sign-in you already have in the AWS, Google Cloud, and Azure CLIs. No cloud passwords or keys are stored."),
            )
            .child(div().flex().gap(px(8.0)).children(PROVIDERS.into_iter().map(|prov| {
                select_pill(t, prov.display_name(), prov == provider)
                    .id(SharedString::from(format!("cpick-prov-{prov:?}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.cloud.selected_provider = Some(prov);
                        let discovery = cx.default_global::<ConnectionsUi>().discovery_account;
                        let picked = pick_account(&this.vm.cloud.accounts, prov, None, discovery);
                        cx.default_global::<ConnectionsUi>().picker_account = picked;
                        cx.notify();
                    }))
            })))
            .child(self.render_picker_account(t, provider, account.as_ref(), state, cx));

        if let Some(acc) = account.as_ref()
            && !expired
        {
            content = content.child(self.render_picker_results(
                t,
                acc,
                results_are_for_account,
                ui.picked,
                cx,
            ));
        }

        // Footer: manual entry on the left, Cancel and Use on the right.
        let picked = ui.picked.filter(|_| results_are_for_account);
        let use_label = match picked {
            Some(PickedResource::JumpHost(_)) => "Use as route",
            _ => "Use this database",
        };
        let manual_account = account.clone();
        let use_account = account.clone();
        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                icon_label_button(
                    t,
                    ButtonTone::Ghost,
                    ButtonSize::Medium,
                    IconName::SquarePen,
                    "Enter a resource ID instead",
                    false,
                )
                .id("cpick-manual")
                .on_click(cx.listener(move |this, _, window, cx| {
                    let draft = manual_resource_draft(provider, manual_account.as_ref());
                    this.open_wizard_with_draft(draft, window, cx);
                })),
            )
            .child(div().flex_1())
            .child(
                soft_button(t, ButtonTone::Ghost, ButtonSize::Medium, "Cancel", false)
                    .id("cpick-cancel")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.vm.modal = None;
                        cx.notify();
                    })),
            )
            .child(
                soft_button(
                    t,
                    ButtonTone::Primary,
                    ButtonSize::Medium,
                    use_label,
                    picked.is_none(),
                )
                .id("cpick-use")
                .on_click(cx.listener(move |this, _, window, cx| {
                    let draft = match picked {
                        Some(PickedResource::Database(i)) => this
                            .vm
                            .cloud
                            .discovered_dbs
                            .get(i)
                            .map(|r| draft_from_database(r, use_account.as_ref())),
                        Some(PickedResource::JumpHost(i)) => this
                            .vm
                            .cloud
                            .discovered_jumps
                            .get(i)
                            .map(|r| draft_from_jump(r, use_account.as_ref())),
                        None => None,
                    };
                    if let Some(draft) = draft {
                        this.open_wizard_with_draft(draft, window, cx);
                    }
                })),
            );

        super::ask::dialog_frame(
            t,
            "Find a database in the cloud",
            720.0,
            content,
            footer,
            cx,
        )
        .into_any_element()
    }

    fn render_picker_account(
        &self,
        t: &AstryxTokens,
        provider: CloudProvider,
        account: Option<&CloudAccount>,
        state: Option<AccountState>,
        cx: &mut Context<Self>,
    ) -> Div {
        let accounts: Vec<&CloudAccount> = self
            .vm
            .cloud
            .accounts
            .iter()
            .filter(|a| a.provider == provider)
            .collect();
        let block = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(radii::CONTAINER))
            .bg(t.sunken)
            .border_1()
            .border_color(t.border_subtle);

        if accounts.is_empty() {
            return block
                .child(
                    div()
                        .text_size(px(type_scale::LABEL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_primary)
                        .child(format!("No {} account is linked yet", provider_short(provider))),
                )
                .child(
                    div()
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_secondary)
                        .child("Link one on Connections. It uses the sign-in you already have in that provider's CLI."),
                )
                .child(
                    div().child(
                        icon_label_button(
                            t,
                            ButtonTone::Secondary,
                            ButtonSize::Small,
                            IconName::Link,
                            "Link an account",
                            false,
                        )
                        .id("cpick-link")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.vm.modal = None;
                            this.vm.route = Some(AppRoute::CloudAccounts);
                            cx.notify();
                        })),
                    ),
                );
        }

        let verifying = matches!(state, Some(AccountState::Verifying));
        let expired = matches!(state, Some(AccountState::Expired(_)));
        let acc_verify = account.cloned();
        let acc_discover = account.cloned();
        let picker_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .children(accounts.iter().map(|a| {
                let id = a.id;
                let label = if a.profile_selector.trim().is_empty() {
                    a.display_name.clone()
                } else {
                    format!("{} · {}", a.display_name, a.profile_selector.trim())
                };
                select_pill(t, label, account.is_some_and(|x| x.id == id))
                    .id(SharedString::from(format!("cpick-acc-{id}")))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.default_global::<ConnectionsUi>().picker_account = Some(id);
                        cx.notify();
                    }))
            }))
            .child(div().flex_1())
            .child(
                icon_label_button(
                    t,
                    ButtonTone::Secondary,
                    ButtonSize::Small,
                    IconName::ShieldCheck,
                    "Verify",
                    verifying || account.is_none(),
                )
                .id("cpick-verify")
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(a) = acc_verify.clone() {
                        this.verify_cloud_account(a, cx);
                    }
                })),
            )
            .child(
                icon_label_button(
                    t,
                    ButtonTone::Primary,
                    ButtonSize::Small,
                    IconName::ScanSearch,
                    "Discover",
                    self.vm.cloud.loading || expired || account.is_none(),
                )
                .id("cpick-discover")
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(a) = acc_discover.clone() {
                        this.discover_cloud_account(a, cx);
                    }
                })),
            );

        let status: Option<AnyElement> = match (state, account) {
            (Some(AccountState::Verifying), Some(a)) => Some(
                status_line(
                    t,
                    status_pill(t, "◌ Verifying…", SemanticTone::Accent),
                    format!(
                        "Asking the {} CLI who is signed in…",
                        provider_short(a.provider)
                    ),
                )
                .into_any_element(),
            ),
            (Some(AccountState::Verified(info)), _) => Some(
                status_line(
                    t,
                    status_pill(t, "✓ Verified", SemanticTone::Success),
                    format!(
                        "Signed in as {} · via {}",
                        info.principal,
                        auth_source_label(&info)
                    ),
                )
                .into_any_element(),
            ),
            (Some(AccountState::Expired(_)), Some(a)) => {
                Some(expired_sign_in_banner(t, a, None, "cpick-exp", cx).into_any_element())
            }
            (Some(AccountState::Unverified), _) => Some(
                status_line(
                    t,
                    status_pill(t, "Not verified", SemanticTone::Neutral),
                    "Verify to see who is signed in, or discover straight away.".to_string(),
                )
                .into_any_element(),
            ),
            _ => None,
        };

        block
            .child(picker_row)
            .when_some(status, |el, s| el.child(s))
    }

    fn render_picker_results(
        &self,
        t: &AstryxTokens,
        account: &CloudAccount,
        results_are_for_account: bool,
        picked: Option<PickedResource>,
        cx: &mut Context<Self>,
    ) -> Div {
        let cloud = &self.vm.cloud;
        let mut section = div().flex().flex_col().gap(px(10.0));

        if cloud.loading && results_are_for_account {
            section = section.child(state_banner(
                t,
                SemanticTone::Accent,
                format!(
                    "Listing databases and jump hosts with {}…",
                    account.display_name
                ),
                "Uses your CLI sign-in. Nothing is changed in your cloud account.",
                None,
            ));
            // Placeholder rows while the CLI answers; they carry no data.
            let mut skeleton = div()
                .flex()
                .flex_col()
                .rounded(px(radii::CONTAINER))
                .border_1()
                .border_color(t.border);
            for (i, width) in [0.38_f32, 0.30, 0.42].into_iter().enumerate() {
                skeleton = skeleton.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .px(px(16.0))
                        .py(px(14.0))
                        .when(i > 0, |el| el.border_t_1().border_color(t.border_subtle))
                        .child(div().size(px(16.0)).rounded_full().bg(t.surface_raised))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .flex_1()
                                .child(
                                    div()
                                        .h(px(10.0))
                                        .w(gpui_kit::relative(width))
                                        .rounded_full()
                                        .bg(t.surface_raised),
                                )
                                .child(
                                    div()
                                        .h(px(8.0))
                                        .w(gpui_kit::relative(width + 0.3))
                                        .rounded_full()
                                        .bg(t.surface_raised),
                                ),
                        ),
                );
            }
            return section.child(skeleton);
        }

        if !results_are_for_account {
            return section.child(
                div()
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_secondary)
                    .child(format!(
                        "Choose Discover to list databases and jump hosts that {} can see.",
                        account.display_name
                    )),
            );
        }

        if let Some(warn) = &cloud.permission_warning {
            section = section.child(state_banner(
                t,
                SemanticTone::Warning,
                "✕ Some resources could not be listed",
                warn.clone(),
                Some("What to do: ask your cloud administrator for list permissions for this role, or choose Enter a resource ID instead.".to_string()),
            ));
        }

        if cloud.discovered_dbs.is_empty() && cloud.discovered_jumps.is_empty() {
            if cloud.permission_warning.is_none() {
                section = section.child(
                    div()
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_secondary)
                        .child("No databases or jump hosts were listed for this account. Check the project, region, or subscription, then discover again."),
                );
            }
            return section;
        }

        section = section.child(
            div()
                .text_size(px(type_scale::SMALL))
                .text_color(t.text_secondary)
                .child(format!(
                    "Found with {}. Pick one to start a new connection; nothing is saved until you choose Save.",
                    account.display_name
                )),
        );

        if !cloud.discovered_dbs.is_empty() {
            let mut list = div()
                .flex()
                .flex_col()
                .rounded(px(radii::CONTAINER))
                .border_1()
                .border_color(t.border)
                .overflow_hidden();
            for (i, r) in cloud.discovered_dbs.iter().enumerate() {
                let selected = picked == Some(PickedResource::Database(i));
                list = list.child(selectable_row(
                    t,
                    SharedString::from(format!("cpick-db-{i}")),
                    selected,
                    resource_row(
                        t,
                        i == 0,
                        IconName::Database,
                        r,
                        database_detail(r),
                        radio(t, selected),
                    ),
                    cx.listener(move |_, _, _, cx| {
                        cx.default_global::<ConnectionsUi>().picked =
                            Some(PickedResource::Database(i));
                        cx.notify();
                    }),
                ));
            }
            section = section.child(section_header(t, "Databases")).child(list);
        }

        if !cloud.discovered_jumps.is_empty() {
            let mut list = div()
                .flex()
                .flex_col()
                .rounded(px(radii::CONTAINER))
                .border_1()
                .border_color(t.border)
                .overflow_hidden();
            for (i, r) in cloud.discovered_jumps.iter().enumerate() {
                let selected = picked == Some(PickedResource::JumpHost(i));
                list = list.child(selectable_row(
                    t,
                    SharedString::from(format!("cpick-jump-{i}")),
                    selected,
                    resource_row(
                        t,
                        i == 0,
                        IconName::Route,
                        r,
                        jump_detail(r),
                        radio(t, selected),
                    ),
                    cx.listener(move |_, _, _, cx| {
                        cx.default_global::<ConnectionsUi>().picked =
                            Some(PickedResource::JumpHost(i));
                        cx.notify();
                    }),
                ));
            }
            section = section.child(section_header(t, "Jump hosts")).child(list);
        }
        section
    }
}

fn status_line(t: &AstryxTokens, pill: Div, text: String) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .min_w_0()
        .child(pill)
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(type_scale::SMALL))
                .text_color(t.text_secondary)
                .child(text),
        )
}

fn selectable_row(
    t: &AstryxTokens,
    id: SharedString,
    selected: bool,
    row: Div,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let hover = t.surface_hover;
    div()
        .id(id)
        .cursor_pointer()
        .when(selected, |el| el.bg(t.selection))
        .when(!selected, |el| el.hover(move |s| s.bg(hover)))
        .on_click(on_click)
        .child(row)
}

#[cfg(test)]
mod tests {
    use super::pick_account;
    use chrono::Utc;
    use ds_domain::{CloudAccount, CloudProvider};
    use uuid::Uuid;

    fn account(provider: CloudProvider) -> CloudAccount {
        CloudAccount {
            id: Uuid::new_v4(),
            provider,
            display_name: "acc".into(),
            profile_selector: String::new(),
            scope_id: None,
            secondary_scope: None,
            credential_ref: None,
            principal_summary: None,
            last_verified_at: None,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn picks_the_remembered_then_discovery_then_first_account_of_the_provider() {
        let aws1 = account(CloudProvider::Aws);
        let aws2 = account(CloudProvider::Aws);
        let gcp = account(CloudProvider::Gcp);
        let all = vec![aws1.clone(), aws2.clone(), gcp.clone()];

        assert_eq!(
            pick_account(&all, CloudProvider::Aws, Some(aws2.id), Some(aws1.id)),
            Some(aws2.id)
        );
        assert_eq!(
            pick_account(&all, CloudProvider::Aws, Some(gcp.id), Some(aws2.id)),
            Some(aws2.id)
        );
        assert_eq!(
            pick_account(&all, CloudProvider::Aws, None, None),
            Some(aws1.id)
        );
        assert_eq!(
            pick_account(&all, CloudProvider::Gcp, Some(aws1.id), None),
            Some(gcp.id)
        );
        assert_eq!(pick_account(&all, CloudProvider::Azure, None, None), None);
    }
}
