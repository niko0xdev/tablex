//! "Find a database in the cloud" dialog: choose a provider and a linked account, verify the
//! CLI sign-in, list databases and jump hosts, and pick one to prefill the connection dialog.
//! Nothing is saved until the user saves the connection.

use super::cloud::{
    AccountState, ConnectionsUi, PickedResource, auth_source_label, cli_name, draft_from_database,
    draft_from_jump, expired_subject, manual_resource_draft, provider_short, sign_in_command,
};
use super::data::{page_button, tint_pill};
use super::settings::{PageInput, page_input_value, seg, seg_track};
use super::*;
use ds_design_system::{ButtonTone, sizes, type_scale};
use ds_domain::{DiscoveredResource, DiscoveredResourceKind};
use gpui_kit::{Div, Hsla};

/// Key of the "Enter it by hand" input shown when listing is not allowed.
const MANUAL_KEY: &str = "cloud-manual-resource";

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

/// Endpoint line for a discovered database: `host:port`, or that none was listed.
fn database_endpoint(r: &DiscoveredResource) -> String {
    match (&r.host, r.port) {
        (Some(h), Some(p)) => format!("{h}:{p}"),
        (Some(h), None) => h.clone(),
        _ => "No endpoint listed".to_string(),
    }
}

/// Kind caption for a jump host.
fn jump_kind(r: &DiscoveredResource) -> &'static str {
    match r.resource_kind {
        DiscoveredResourceKind::SsmManagedNode => "SSM managed node",
        DiscoveredResourceKind::BastionOrJumpHost => "Bastion or jump host",
        DiscoveredResourceKind::DatabaseInstance | DiscoveredResourceKind::DatabaseCluster => {
            "Database"
        }
    }
}

/// Short provider label for the provider switch.
fn provider_label(p: CloudProvider) -> &'static str {
    match p {
        CloudProvider::Aws => "AWS",
        CloudProvider::Gcp => "Google Cloud",
        CloudProvider::Azure => "Azure",
    }
}

/// One selectable resource: radio, name and kind, endpoint, and a Private or Public pill.
fn resource_choice(
    t: &AstryxTokens,
    id: SharedString,
    selected: bool,
    name: String,
    kind: String,
    endpoint: String,
    private: bool,
) -> gpui_kit::Stateful<Div> {
    let hover = t.surface_hover;
    let (pill_bg, pill_fg, icon, label): (Hsla, Hsla, IconName, &str) = if private {
        (t.success_bg, t.success, IconName::Lock, "PRIVATE")
    } else {
        (t.warning_bg, t.warning, IconName::Globe, "PUBLIC")
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(12.0))
        .min_h(px(56.0))
        .px(px(14.0))
        .py(px(8.0))
        .rounded(px(radii::CONTAINER))
        .cursor_pointer()
        .map(|el| {
            if selected {
                el.bg(t.selection).border_2().border_color(t.focus_ring)
            } else {
                el.border_1()
                    .border_color(t.border)
                    .hover(move |s| s.bg(hover))
            }
        })
        .child(
            div()
                .flex_shrink_0()
                .size(px(16.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .map(|el| {
                    if selected {
                        el.bg(t.focus_ring)
                            .child(div().size(px(6.0)).rounded_full().bg(t.popover))
                    } else {
                        el.border_1().border_color(t.border_strong)
                    }
                }),
        )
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
                        .items_center()
                        .gap(px(8.0))
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(type_scale::BODY))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(name),
                        )
                        .child(
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.text_secondary)
                                .child(kind),
                        ),
                )
                .child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(type_scale::MONO_FAMILY)
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_muted)
                        .child(endpoint),
                ),
        )
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(4.0))
                .h(px(20.0))
                .px(px(8.0))
                .rounded_full()
                .bg(pill_bg)
                .text_size(px(type_scale::CAPTION))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pill_fg)
                .child(lucide(icon, 11.0, pill_fg))
                .child(label),
        )
}

/// A labelled select-like box (value and chevron), for the profile and region.
fn select_box(
    t: &AstryxTokens,
    label: &'static str,
    value: String,
    mono: bool,
    chevron: bool,
) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(180.0))
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(type_scale::LABEL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_primary)
                .child(label),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .h(px(32.0))
                .px(px(10.0))
                .rounded(px(radii::ELEMENT))
                .bg(t.sunken)
                .border_1()
                .border_color(t.border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .when(mono, |el| {
                            el.font_family(type_scale::MONO_FAMILY)
                                .text_size(px(type_scale::CODE))
                        })
                        .when(!mono, |el| el.text_size(px(type_scale::LABEL)))
                        .text_color(t.text_primary)
                        .child(value),
                )
                .when(chevron, |el| {
                    el.child(lucide(IconName::ChevronDown, 14.0, t.text_secondary))
                }),
        )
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
        let expired = matches!(state, Some(AccountState::Expired));
        let results_are_for_account =
            account.is_some() && ui.discovery_account == account.as_ref().map(|a| a.id);
        let manual = page_input_value(cx, MANUAL_KEY).trim().to_string();
        let denied = results_are_for_account
            && self.vm.cloud.permission_warning.is_some()
            && !self.vm.cloud.loading;

        let providers = seg_track(t)
            .p(px(3.0))
            .rounded(px(radii::CONTAINER))
            .gap(px(2.0))
            .children(PROVIDERS.into_iter().map(|prov| {
                seg(t, provider_label(prov), prov == provider, 12.0)
                    .flex_1()
                    .justify_center()
                    .h(px(30.0))
                    .rounded(px(9.0))
                    .text_size(px(type_scale::LABEL))
                    .when(prov == provider, |el| el.bg(t.popover))
                    .id(SharedString::from(format!("cpick-prov-{prov:?}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.cloud.selected_provider = Some(prov);
                        let discovery = cx.default_global::<ConnectionsUi>().discovery_account;
                        let picked = pick_account(&this.vm.cloud.accounts, prov, None, discovery);
                        cx.default_global::<ConnectionsUi>().picker_account = picked;
                        cx.notify();
                    }))
            }));

        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .pt(px(4.0))
            .pb(px(18.0))
            .child(
                div()
                    .mt(px(-12.0))
                    .text_size(px(type_scale::LABEL))
                    .text_color(t.text_secondary)
                    .child("Reuses the sign-in you already have in the AWS, Google Cloud, and Azure CLIs. No cloud passwords or keys are stored."),
            )
            .child(providers)
            .child(self.render_picker_account(t, provider, account.as_ref(), state, results_are_for_account, cx));

        if let Some(acc) = account.as_ref() {
            if expired {
                content = content.child(self.render_picker_expired(t, acc, cx));
            } else {
                content = content.child(self.render_picker_results(
                    t,
                    acc,
                    results_are_for_account,
                    ui.picked,
                    cx,
                ));
            }
        }

        // Footer: manual entry on the left, Cancel and Use on the right.
        let picked = ui.picked.filter(|_| results_are_for_account);
        let use_manual = denied && !manual.is_empty();
        let use_label = match picked {
            Some(PickedResource::JumpHost(_)) => "Use as route",
            _ => "Use this database",
        };
        let manual_account = account.clone();
        let use_account = account.clone();
        let footer = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .pt(px(14.0))
            .border_t_1()
            .border_color(t.border)
            .child(
                page_button(
                    t,
                    ButtonTone::Ghost,
                    Some(IconName::SquarePen),
                    "Enter a resource ID instead",
                    sizes::ELEMENT_MD,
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
                page_button(
                    t,
                    ButtonTone::Secondary,
                    None,
                    "Cancel",
                    sizes::ELEMENT_MD,
                    false,
                )
                .px(px(14.0))
                .id("cpick-cancel")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.modal = None;
                    cx.notify();
                })),
            )
            .child(
                page_button(
                    t,
                    ButtonTone::Primary,
                    None,
                    use_label,
                    sizes::ELEMENT_MD,
                    picked.is_none() && !use_manual,
                )
                .px(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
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
                        None if use_manual => {
                            let mut d = manual_resource_draft(provider, use_account.as_ref());
                            let entered = page_input_value(cx, MANUAL_KEY).trim().to_string();
                            match entered.rsplit_once(':') {
                                Some((host, port)) if port.parse::<u16>().is_ok() => {
                                    d.host = host.to_string();
                                    d.port = port.to_string();
                                }
                                _ => d.host = entered,
                            }
                            Some(d)
                        }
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
        has_results: bool,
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
            .px(px(14.0))
            .py(px(12.0))
            .rounded(px(radii::CONTAINER))
            .bg(t.surface)
            .border_1()
            .border_color(t.border);

        let Some(acc) = account else {
            return block
                .child(
                    div()
                        .text_size(px(type_scale::BODY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(format!("No {} account is linked yet", provider_label(provider))),
                )
                .child(
                    div()
                        .text_size(px(type_scale::CODE))
                        .text_color(t.text_secondary)
                        .child("Link one on Connections. It uses the sign-in you already have in that provider's CLI."),
                )
                .child(
                    page_button(
                        t,
                        ButtonTone::Secondary,
                        Some(IconName::Link),
                        "Link an account",
                        sizes::ELEMENT_SM,
                        false,
                    )
                    .self_start()
                    .id("cpick-link")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.vm.modal = None;
                        this.vm.route = Some(AppRoute::CloudAccounts);
                        cx.default_global::<ConnectionsUi>().link_open = true;
                        cx.notify();
                    })),
                );
        };

        let verifying = matches!(state, Some(AccountState::Verifying));
        let expired = matches!(state, Some(AccountState::Expired));
        let last_known = self.vm.cloud.verified_identities.get(&acc.id).cloned();
        let method = last_known
            .as_ref()
            .map(auth_source_label)
            .unwrap_or_else(|| cli_name(acc.provider).to_string());
        let profile_label = match acc.provider {
            CloudProvider::Aws => "Profile",
            CloudProvider::Gcp => "Project",
            CloudProvider::Azure => "Subscription",
        };
        let handle = match acc.provider {
            CloudProvider::Aws => Some(acc.profile_selector.clone()).filter(|s| !s.is_empty()),
            _ => acc.scope_id.clone().filter(|s| !s.is_empty()),
        }
        .unwrap_or_else(|| acc.display_name.clone());
        let region = acc
            .secondary_scope
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Not set".to_string());
        let several = accounts.len() > 1;
        let next = several.then(|| {
            let i = accounts.iter().position(|a| a.id == acc.id).unwrap_or(0);
            accounts[(i + 1) % accounts.len()].id
        });
        let acc_verify = acc.clone();
        let acc_discover = acc.clone();

        let row = div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap(px(10.0))
            .child(
                select_box(t, profile_label, handle, true, several)
                    .id("cpick-account")
                    .when_some(next, |el, id| {
                        el.cursor_pointer()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.default_global::<ConnectionsUi>().picker_account = Some(id);
                                cx.notify();
                            }))
                    }),
            )
            .child(select_box(t, "Region", region, false, false))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(32.0))
                    .child(tint_pill(
                        method,
                        t.surface_raised,
                        t.text_secondary,
                        11.5,
                        22.0,
                        9.0,
                    ))
                    .child(
                        page_button(
                            t,
                            ButtonTone::Secondary,
                            None,
                            if verifying {
                                "Verifying\u{2026}"
                            } else {
                                "Verify"
                            },
                            sizes::ELEMENT_MD,
                            verifying,
                        )
                        .id("cpick-verify")
                        .when(!verifying, |el| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                this.verify_cloud_account(acc_verify.clone(), cx);
                            }))
                        }),
                    )
                    .when(!has_results && !expired, |el| {
                        el.child(
                            page_button(
                                t,
                                ButtonTone::Primary,
                                None,
                                "Discover",
                                sizes::ELEMENT_MD,
                                self.vm.cloud.loading,
                            )
                            .id("cpick-discover")
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.discover_cloud_account(acc_discover.clone(), cx);
                                },
                            )),
                        )
                    }),
            );

        let pill = |label: &'static str, bg: Hsla, fg: Hsla| {
            tint_pill(label, bg, fg, type_scale::CAPTION, 18.0, 7.0)
        };
        let status: Option<Div> = match &state {
            Some(AccountState::Verifying) => Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(type_scale::CODE))
                    .text_color(t.text_secondary)
                    .child(pill("\u{25cc} Verifying", t.info_bg, t.info))
                    .child(format!(
                        "Asking the {} CLI who is signed in\u{2026}",
                        provider_short(acc.provider)
                    )),
            ),
            Some(AccountState::Verified(info)) => Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .min_w_0()
                    .text_size(px(type_scale::CODE))
                    .text_color(t.text_secondary)
                    .child(pill("\u{2713} Verified", t.success_bg, t.success))
                    .child(div().flex_shrink_0().child("Signed in as"))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_primary)
                            .child(info.principal.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .child(format!("\u{00b7} via {}", auth_source_label(info))),
                    ),
            ),
            Some(AccountState::Expired) => Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .min_w_0()
                    .text_size(px(type_scale::CODE))
                    .text_color(t.text_secondary)
                    .child(pill("\u{25b3} Expired", t.warning_bg, t.warning))
                    .when_some(last_known, |el, info| {
                        el.child(div().flex_shrink_0().child("Last verified as"))
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .font_family(type_scale::MONO_FAMILY)
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(t.text_muted)
                                    .child(info.principal),
                            )
                    }),
            ),
            Some(AccountState::Unverified) => Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(type_scale::CODE))
                    .text_color(t.text_secondary)
                    .child(pill(
                        "\u{25cb} Not verified",
                        t.surface_raised,
                        t.text_secondary,
                    ))
                    .child("Verify to see who is signed in, or discover straight away."),
            ),
            None => None,
        };
        block.child(row).children(status)
    }

    /// Expired sign-in: what ended, the command to run, and why nothing is listed.
    fn render_picker_expired(
        &self,
        t: &AstryxTokens,
        acc: &CloudAccount,
        cx: &mut Context<Self>,
    ) -> Div {
        let command = sign_in_command(acc);
        let copy = command.clone();
        let hover = t.surface_hover;
        let region = acc.secondary_scope.clone().filter(|s| !s.is_empty());
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.0))
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.warning_bg)
                    .child(div().pt(px(2.0)).child(lucide(IconName::TriangleAlert, 16.0, t.warning)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child("\u{25b3} The sign-in for this account has expired."),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::CODE))
                                    .text_color(t.text_secondary)
                                    .child(format!(
                                        "{} ended, so resources cannot be listed. Database Studio never sees the token.",
                                        expired_subject(acc)
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .mt(px(2.0))
                                    .child(
                                        page_button(
                                            t,
                                            ButtonTone::Primary,
                                            Some(IconName::LogIn),
                                            "Sign in again",
                                            sizes::ELEMENT_MD,
                                            true,
                                        )
                                        .px(px(14.0))
                                        .id("cpick-signin"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(type_scale::SMALL))
                                            .text_color(t.text_secondary)
                                            .child("Run"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .h(px(28.0))
                                            .px(px(10.0))
                                            .rounded(px(8.0))
                                            .bg(t.surface)
                                            .border_1()
                                            .border_color(t.border)
                                            .font_family(type_scale::MONO_FAMILY)
                                            .text_size(px(type_scale::CODE))
                                            .text_color(t.text_primary)
                                            .child(command),
                                    )
                                    .child(
                                        div()
                                            .id("cpick-copy")
                                            .size(px(28.0))
                                            .rounded(px(8.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(hover))
                                            .child(lucide(IconName::Copy, 14.0, t.text_secondary))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(
                                                    gpui_kit::ClipboardItem::new_string(copy.clone()),
                                                );
                                                this.vm.banner_info = Some(
                                                    "Sign-in command copied. Run it in Terminal, then choose Verify."
                                                        .to_string(),
                                                );
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(t.text_muted)
                                    .child("What to do: run the command in Terminal, finish the sign-in, then choose Verify."),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(12.0))
                    .py(px(22.0))
                    .rounded(px(radii::CONTAINER))
                    .border_1()
                    .border_dashed()
                    .border_color(t.border_strong)
                    .text_size(px(type_scale::CODE))
                    .text_color(t.text_muted)
                    .child(match region {
                        Some(r) => format!("Sign in again to list databases and jump hosts in {r}."),
                        None => "Sign in again to list databases and jump hosts.".to_string(),
                    }),
            )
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
        let mut section = div().flex().flex_col().gap(px(14.0));

        if cloud.loading && results_are_for_account {
            section = section.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(type_scale::BODY))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_primary)
                            .child(lucide(IconName::LoaderCircle, 14.0, t.info))
                            .child(format!(
                                "Listing databases and jump hosts with {}\u{2026}",
                                account.display_name
                            )),
                    )
                    .child(
                        div()
                            .pl(px(22.0))
                            .text_size(px(type_scale::CODE))
                            .text_color(t.text_muted)
                            .child("Listing databases and jump hosts with your CLI sign-in. Nothing is changed in your cloud account."),
                    ),
            );
            // Placeholder rows while the CLI answers; they carry no data.
            let mut skeleton = div().flex().flex_col().gap(px(6.0));
            for (i, (w1, w2)) in [
                (0.38_f32, 0.62_f32),
                (0.30, 0.55),
                (0.42, 0.68),
                (0.34, 0.5),
            ]
            .into_iter()
            .enumerate()
            {
                skeleton = skeleton.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .h(px(56.0))
                        .px(px(14.0))
                        .rounded(px(radii::CONTAINER))
                        .border_1()
                        .border_color(t.border_subtle)
                        .opacity(1.0 - i as f32 * 0.18)
                        .child(div().size(px(16.0)).rounded_full().bg(t.surface_raised))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(7.0))
                                .flex_1()
                                .child(
                                    div()
                                        .h(px(10.0))
                                        .w(gpui_kit::relative(w1))
                                        .rounded_full()
                                        .bg(t.surface_raised),
                                )
                                .child(
                                    div()
                                        .h(px(8.0))
                                        .w(gpui_kit::relative(w2))
                                        .rounded_full()
                                        .bg(t.surface_raised),
                                ),
                        )
                        .child(
                            div()
                                .w(px(72.0))
                                .h(px(18.0))
                                .rounded_full()
                                .bg(t.surface_raised),
                        ),
                );
            }
            return section.child(skeleton);
        }

        if !results_are_for_account {
            return section.child(
                div()
                    .px(px(12.0))
                    .py(px(22.0))
                    .flex()
                    .justify_center()
                    .rounded(px(radii::CONTAINER))
                    .border_1()
                    .border_dashed()
                    .border_color(t.border_strong)
                    .text_size(px(type_scale::CODE))
                    .text_color(t.text_muted)
                    .child(format!(
                        "Choose Discover to list databases and jump hosts that {} can see.",
                        account.display_name
                    )),
            );
        }

        if let Some(warn) = &cloud.permission_warning {
            let code = warn
                .split_whitespace()
                .take(2)
                .collect::<Vec<_>>()
                .join(" ");
            let code = code
                .trim_end_matches(|c: char| c == '.' || c == ',')
                .to_string();
            section = section
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(12.0))
                        .px(px(14.0))
                        .py(px(12.0))
                        .rounded(px(radii::CONTAINER))
                        .bg(t.danger_bg)
                        .child(div().pt(px(2.0)).child(lucide(IconName::ShieldAlert, 16.0, t.danger)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(type_scale::BODY))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.danger)
                                        .child("\u{2715} Some resources could not be listed"),
                                )
                                .child(
                                    div()
                                        .font_family(type_scale::MONO_FAMILY)
                                        .text_size(px(type_scale::CODE))
                                        .text_color(t.text_primary)
                                        .child(code),
                                )
                                .child(
                                    div()
                                        .text_size(px(type_scale::CODE))
                                        .text_color(t.text_secondary)
                                        .child(format!("{warn} Your sign-in may lack list permissions. You can still enter a resource ID by hand.")),
                                )
                                .child(
                                    div()
                                        .text_size(px(type_scale::CODE))
                                        .text_color(t.text_secondary)
                                        .child("What to do: ask your cloud administrator to allow listing for this role, or enter the database below."),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .px(px(14.0))
                        .pt(px(12.0))
                        .pb(px(14.0))
                        .rounded(px(radii::CONTAINER))
                        .border_1()
                        .border_color(t.border)
                        .child(
                            div()
                                .text_size(px(type_scale::LABEL))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child("Enter it by hand"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(type_scale::LABEL))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.text_primary)
                                        .child("Resource ID or endpoint"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .h(px(32.0))
                                        .px(px(10.0))
                                        .rounded(px(radii::ELEMENT))
                                        .bg(t.surface)
                                        .border_1()
                                        .border_color(t.border)
                                        .font_family(type_scale::MONO_FAMILY)
                                        .child(PageInput {
                                            key: MANUAL_KEY,
                                            placeholder: "db-\u{2026} or endpoint:5432",
                                            icon: None,
                                            shell: cx.weak_entity(),
                                            on_enter: None,
                                            plain: true,
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.text_muted)
                                .child("An endpoint is used as the host. Use this database opens the connection dialog to finish the details."),
                        ),
                );
        }

        if cloud.discovered_dbs.is_empty() && cloud.discovered_jumps.is_empty() {
            if cloud.permission_warning.is_none() {
                section = section.child(
                    div()
                        .text_size(px(type_scale::CODE))
                        .text_color(t.text_secondary)
                        .child("No databases or jump hosts were listed for this account. Check the project, region, or subscription, then discover again."),
                );
            }
            return section;
        }

        let note = if cloud.permission_warning.is_some() && cloud.discovered_dbs.is_empty() {
            "Jump hosts only \u{00b7} databases could not be listed".to_string()
        } else {
            format!(
                "Found with {}. Pick one to start a new connection; nothing is saved until you choose Save.",
                account.display_name
            )
        };
        let mut list = div().flex().flex_col().gap(px(8.0)).child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(type_scale::HEADING_3))
                        .line_height(px(20.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child("Discovered resources"),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_muted)
                        .child(note),
                ),
        );
        let group = |label: &'static str| {
            div()
                .mt(px(4.0))
                .text_size(px(type_scale::SMALL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_muted)
                .child(label)
        };
        if !cloud.discovered_dbs.is_empty() {
            list = list.child(group("Databases"));
            for (i, r) in cloud.discovered_dbs.iter().enumerate() {
                let selected = picked == Some(PickedResource::Database(i));
                list = list.child(
                    resource_choice(
                        t,
                        SharedString::from(format!("cpick-db-{i}")),
                        selected,
                        r.display_name.clone(),
                        r.engine_hint
                            .clone()
                            .unwrap_or_else(|| "Database".to_string()),
                        database_endpoint(r),
                        r.private_only,
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.default_global::<ConnectionsUi>().picked =
                            Some(PickedResource::Database(i));
                        cx.notify();
                    })),
                );
            }
        }
        if !cloud.discovered_jumps.is_empty() {
            list = list.child(group("Jump hosts"));
            for (i, r) in cloud.discovered_jumps.iter().enumerate() {
                let selected = picked == Some(PickedResource::JumpHost(i));
                list = list.child(
                    resource_choice(
                        t,
                        SharedString::from(format!("cpick-jump-{i}")),
                        selected,
                        r.display_name.clone(),
                        jump_kind(r).to_string(),
                        r.host.clone().unwrap_or_else(|| r.resource_id.clone()),
                        r.private_only,
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.default_global::<ConnectionsUi>().picked =
                            Some(PickedResource::JumpHost(i));
                        cx.notify();
                    })),
                );
            }
        }
        section.child(list)
    }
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
