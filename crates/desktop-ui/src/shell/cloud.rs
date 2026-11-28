//! Connections page: saved connection profiles as soft cards, then linked cloud accounts and
//! the resources discovered through them.

use super::diagnostics::DiagnosticsOrigin;
use super::settings::{
    empty_state, field, icon_label_button, page_column, page_header, page_scroll, rows_card,
    section_title, select_pill,
};
use super::*;
use ds_design_system::{
    ButtonSize, ButtonTone, icon_button_base, monogram, soft_button, type_scale,
};
use ds_domain::{
    CloudIdentityInfo, ConnectProgress, DiscoveredResource, DiscoveredResourceKind, ErrorCategory,
    TransportHop,
};
use gpui_kit::{Div, Global};
use std::collections::{HashMap, HashSet};

/// Page-local state for confirmations and in-flight cloud checks, shared with the cloud dialog.
#[derive(Default, Clone)]
pub(super) struct ConnectionsUi {
    confirm_delete: Option<Uuid>,
    confirm_unlink: Option<Uuid>,
    pub(super) verifying: HashSet<Uuid>,
    /// Accounts whose CLI sign-in has expired: `(message, remediation)`.
    pub(super) expired: HashMap<Uuid, (String, Option<String>)>,
    /// The account the current discovery results came from.
    pub(super) discovery_account: Option<Uuid>,
    /// The resource chosen in the cloud dialog, cleared when discovery runs again.
    pub(super) picked: Option<PickedResource>,
    /// The account chosen in the cloud dialog.
    pub(super) picker_account: Option<Uuid>,
}

/// A discovered resource selected in the cloud dialog, by list and position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PickedResource {
    Database(usize),
    JumpHost(usize),
}

impl Global for ConnectionsUi {}

pub(super) enum AccountState {
    Verifying,
    Expired(String),
    Verified(CloudIdentityInfo),
    Unverified,
}

pub(super) fn provider_short(p: CloudProvider) -> &'static str {
    match p {
        CloudProvider::Aws => "AWS",
        CloudProvider::Gcp => "GCP",
        CloudProvider::Azure => "Azure",
    }
}

fn provider_monogram(p: CloudProvider) -> &'static str {
    match p {
        CloudProvider::Aws => "AWS",
        CloudProvider::Gcp => "GC",
        CloudProvider::Azure => "AZ",
    }
}

/// Labels and hints for the four account inputs of each provider.
fn account_field_labels(p: CloudProvider) -> [(&'static str, &'static str); 4] {
    match p {
        CloudProvider::Aws => [
            ("Label", "How this account appears in Database Studio."),
            (
                "AWS profile",
                "A profile from ~/.aws/config, such as default or an SSO profile.",
            ),
            ("Account ID", "Optional. Used to tell accounts apart."),
            ("Region", "For example eu-west-2."),
        ],
        CloudProvider::Gcp => [
            ("Label", "How this account appears in Database Studio."),
            ("gcloud account", "The account listed by gcloud auth list."),
            (
                "Project ID",
                "The project that holds your Cloud SQL instances.",
            ),
            ("Region", "Optional."),
        ],
        CloudProvider::Azure => [
            ("Label", "How this account appears in Database Studio."),
            ("Azure account", "The account you signed in with az login."),
            ("Tenant ID", "The Microsoft Entra tenant."),
            (
                "Subscription ID",
                "The subscription that holds your databases.",
            ),
        ],
    }
}

/// Short, explicit name for where the identity came from. Google Cloud says whether
/// Application Default Credentials (ADC) are set up, since the Cloud SQL proxy needs them.
pub(super) fn auth_source_label(info: &CloudIdentityInfo) -> String {
    if info.provider == CloudProvider::Gcp {
        if info.auth_source.contains("(ADC)") {
            return "gcloud CLI + ADC".to_string();
        }
        if info.auth_source.contains("gcloud CLI only") {
            return "gcloud CLI (ADC not set up)".to_string();
        }
    }
    info.auth_source.clone()
}

/// The exact command that signs the account's CLI in again, e.g.
/// `aws sso login --profile prod-sso`. Shown in monospace and copied, never run by the app.
fn sign_in_command(acc: &CloudAccount) -> String {
    match acc.provider {
        CloudProvider::Aws => format!(
            "aws sso login --profile {}",
            if acc.profile_selector.trim().is_empty() {
                "default"
            } else {
                acc.profile_selector.trim()
            }
        ),
        CloudProvider::Gcp => "gcloud auth login".to_string(),
        CloudProvider::Azure => "az login".to_string(),
    }
}

/// What the expired sign-in was for, e.g. `The AWS SSO session for prod-sso`.
fn expired_subject(acc: &CloudAccount) -> String {
    match acc.provider {
        CloudProvider::Aws => format!(
            "The AWS SSO session for {}",
            if acc.profile_selector.trim().is_empty() {
                "default"
            } else {
                acc.profile_selector.trim()
            }
        ),
        CloudProvider::Gcp => "The gcloud CLI sign-in".to_string(),
        CloudProvider::Azure => "The Azure CLI sign-in".to_string(),
    }
}

/// Warning shown when a cloud CLI sign-in has expired: what ended, what is paused, and the
/// exact command to sign in again, with a copy button. The app never runs the command.
pub(super) fn expired_sign_in_banner(
    t: &AstryxTokens,
    acc: &CloudAccount,
    detail: Option<&str>,
    id_prefix: &str,
    cx: &mut Context<StudioShell>,
) -> Div {
    let command = sign_in_command(acc);
    let copy_command = command.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .px(px(14.0))
        .py(px(12.0))
        .rounded(px(radii::CONTAINER))
        .bg(t.warning_bg)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(type_scale::LABEL))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.warning)
                .child(lucide(IconName::TriangleAlert, 14.0, t.warning))
                .child("Session expired"),
        )
        .child(
            div()
                .text_size(px(type_scale::SMALL))
                .line_height(px(18.0))
                .text_color(t.warning)
                .child(format!(
                    "{} has ended. Verify and Discover are paused until you sign in again. Sign in again in Terminal with this command, then choose Verify:",
                    expired_subject(acc)
                )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(radii::ELEMENT))
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.border)
                        .font_family(type_scale::MONO_FAMILY)
                        .text_size(px(type_scale::CODE))
                        .text_color(t.text_primary)
                        .child(command),
                )
                .child(
                    icon_label_button(
                        t,
                        ButtonTone::Secondary,
                        ButtonSize::Small,
                        IconName::Copy,
                        "Copy command",
                        false,
                    )
                    .id(SharedString::from(format!("{id_prefix}-copy-{}", acc.id)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                            copy_command.clone(),
                        ));
                        this.vm.banner_info = Some(
                            "Sign-in command copied. Run it in Terminal, then choose Verify."
                                .to_string(),
                        );
                        cx.notify();
                    })),
                ),
        )
        .when_some(detail.filter(|d| !d.trim().is_empty()), |el, d| {
            el.child(
                div()
                    .text_size(px(type_scale::CAPTION))
                    .text_color(t.warning)
                    .child(d.to_string()),
            )
        })
}

/// `Opening SSH tunnel… 2 of 4`, or the uncounted phase the orchestrator is in. Before the
/// first report it only says `Connecting…`; no step count is ever invented.
fn connecting_text(progress: Option<&ConnectProgress>) -> String {
    match progress {
        Some(p) if p.total > 0 => format!("{}… {} of {}", p.label, p.index, p.total),
        Some(p) => format!("{}…", p.label),
        None => "Connecting…".to_string(),
    }
}

/// Status line for a card that is connecting: spinner glyph, text, and one segment per stage.
fn connecting_status(t: &AstryxTokens, progress: Option<&ConnectProgress>) -> Div {
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .min_w_0()
        .child(lucide(IconName::LoaderCircle, 12.0, t.info))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(type_scale::CAPTION))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.info)
                .child(connecting_text(progress)),
        );
    if let Some(p) = progress.filter(|p| p.total > 0) {
        row = row.child(
            div()
                .flex()
                .flex_shrink_0()
                .gap(px(3.0))
                .children((1..=p.total).map(|i| {
                    div()
                        .w(px(14.0))
                        .h(px(4.0))
                        .rounded_full()
                        .bg(if i <= p.index {
                            t.info
                        } else {
                            t.surface_raised
                        })
                })),
        );
    }
    row
}

/// Confirmation copy for deleting a profile. It only mentions the Keychain when the profile
/// has a saved password there.
fn delete_confirm_copy(p: &ConnectionProfile) -> String {
    if p.remember_secret || p.auth_secret_ref.is_some() {
        format!(
            "Delete {}? Its saved password is removed from Keychain too. This cannot be undone.",
            p.name
        )
    } else {
        format!(
            "Delete {}? It is disconnected and removed from this Mac. This cannot be undone.",
            p.name
        )
    }
}

fn hop_name(h: &TransportHop) -> &'static str {
    match h {
        TransportHop::Direct => "Direct",
        TransportHop::Ssh { .. } => "SSH tunnel",
        TransportHop::Socks5 { .. } => "SOCKS5 proxy",
        TransportHop::KubernetesPortForward { .. } => "Kubernetes port-forward",
        TransportHop::AwsSsm { .. } => "AWS SSM",
        TransportHop::GcpCloudSqlProxy { .. } => "Cloud SQL Auth Proxy",
        TransportHop::GcpIapTunnel { .. } => "GCP IAP",
        TransportHop::AzureBastion { .. } => "Azure Bastion",
    }
}

fn tls_short(mode: TlsMode) -> &'static str {
    match mode {
        TlsMode::VerifyFull => "TLS verify full",
        TlsMode::VerifyCa => "TLS verify CA",
        TlsMode::Require => "TLS without host check",
        TlsMode::Disable => "No TLS",
        TlsMode::LoopbackProxy => "Encrypted by proxy",
    }
}

/// Route and TLS summary for a profile card, e.g. `SSH tunnel · TLS verify full`.
fn route_summary(p: &ConnectionProfile) -> String {
    if p.engine.is_file_based() {
        return "Local file".to_string();
    }
    let hops = if p.transport.hops.is_empty() {
        "Direct".to_string()
    } else {
        p.transport
            .hops
            .iter()
            .map(hop_name)
            .collect::<Vec<_>>()
            .join(" → ")
    };
    format!("{hops} · {}", tls_short(p.tls_policy.mode))
}

pub(super) fn engine_from_hint(hint: Option<&str>) -> Option<EngineKind> {
    let h = hint?.to_ascii_lowercase();
    if h.contains("maria") {
        Some(EngineKind::MariaDb)
    } else if h.contains("mysql") {
        Some(EngineKind::Mysql)
    } else if h.contains("postgres") {
        Some(EngineKind::Postgres)
    } else {
        None
    }
}

/// `(resource group, bastion name)` from an Azure resource ID.
fn azure_bastion_parts(resource_id: &str) -> (String, String) {
    let parts: Vec<&str> = resource_id.split('/').filter(|s| !s.is_empty()).collect();
    let rg = parts
        .iter()
        .position(|s| s.eq_ignore_ascii_case("resourceGroups"))
        .and_then(|i| parts.get(i + 1))
        .map(|s| (*s).to_string())
        .unwrap_or_default();
    let name = parts.last().map(|s| (*s).to_string()).unwrap_or_default();
    (rg, name)
}

/// Draft for a discovered database. Only fields the discovery actually returned are used.
pub(super) fn draft_from_database(
    r: &DiscoveredResource,
    account: Option<&CloudAccount>,
) -> ConnectionWizardDraft {
    let mut d = ConnectionWizardDraft {
        cloud_account_id: account.map(|a| a.id),
        name: r.display_name.clone(),
        ..ConnectionWizardDraft::default()
    };
    if let Some(engine) = engine_from_hint(r.engine_hint.as_deref()) {
        d.engine = engine;
    }
    if let Some(port) = r.port.or(d.engine.default_port()) {
        d.port = port.to_string();
    }
    if let Some(host) = &r.host {
        d.host = host.clone();
    }
    match r.provider {
        CloudProvider::Aws => {
            if let Some(region) = &r.region_or_zone {
                d.aws_region = region.clone();
            }
        }
        CloudProvider::Gcp => {
            d.transport_kind = TransportKindChoice::GcpCloudSql;
            d.gcp_connection_name = r.resource_id.clone();
            d.gcp_private_ip = r.private_only;
        }
        CloudProvider::Azure => {}
    }
    d
}

/// Draft that routes through a discovered jump host, opened on the connectivity step.
pub(super) fn draft_from_jump(
    r: &DiscoveredResource,
    account: Option<&CloudAccount>,
) -> ConnectionWizardDraft {
    let mut d = ConnectionWizardDraft {
        cloud_account_id: account.map(|a| a.id),
        tab: WizardTab::Connectivity,
        ..ConnectionWizardDraft::default()
    };
    match (r.provider, r.resource_kind) {
        (CloudProvider::Aws, _) => {
            d.transport_kind = TransportKindChoice::AwsSsm;
            d.aws_ssm_target = r.resource_id.clone();
            if let Some(region) = &r.region_or_zone {
                d.aws_region = region.clone();
            }
            if let Some(acc) = account {
                d.aws_profile = acc.profile_selector.clone();
            }
        }
        (CloudProvider::Gcp, _) => {
            d.transport_kind = TransportKindChoice::GcpIapSsh;
            d.gcp_vm_name = r.resource_id.clone();
            if let Some(zone) = &r.region_or_zone {
                d.gcp_zone = zone.clone();
            }
            if let Some(project) = account.and_then(|a| a.scope_id.clone()) {
                d.gcp_project = project;
            }
        }
        (CloudProvider::Azure, _) => {
            d.transport_kind = TransportKindChoice::AzureBastionSsh;
            let (rg, name) = azure_bastion_parts(&r.resource_id);
            d.azure_rg = rg;
            d.azure_bastion = name;
        }
    }
    d
}

/// A draft for entering a cloud resource by hand, opened on the connectivity step with the
/// provider's usual route selected.
pub(super) fn manual_resource_draft(
    provider: CloudProvider,
    account: Option<&CloudAccount>,
) -> ConnectionWizardDraft {
    ConnectionWizardDraft {
        tab: WizardTab::Connectivity,
        cloud_account_id: account.map(|a| a.id),
        transport_kind: match provider {
            CloudProvider::Aws => TransportKindChoice::AwsSsm,
            CloudProvider::Gcp => TransportKindChoice::GcpCloudSql,
            CloudProvider::Azure => TransportKindChoice::AzureBastionSsh,
        },
        ..ConnectionWizardDraft::default()
    }
}

impl StudioShell {
    /// Asks the account's CLI who is signed in. An expired sign-in is remembered per account
    /// so Connections and the cloud dialog can explain it.
    pub(super) fn verify_cloud_account(&mut self, acc: CloudAccount, cx: &mut Context<Self>) {
        let acc_id = acc.id;
        let ui = cx.default_global::<ConnectionsUi>();
        if !ui.verifying.insert(acc_id) {
            return;
        }
        ui.expired.remove(&acc_id);
        cx.notify();
        let clouds = self.services.clouds.clone();
        let handle = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move { clouds.resolve_identity(&acc).await })
                .await;
            let _ = this.update(cx, |this, cx| {
                let ui = cx.default_global::<ConnectionsUi>();
                ui.verifying.remove(&acc_id);
                match res {
                    Ok(Ok(info)) => {
                        this.vm.cloud.verified_identities.insert(acc_id, info);
                    }
                    Ok(Err(e)) if e.category == ErrorCategory::AuthExpired => {
                        this.vm.cloud.verified_identities.remove(&acc_id);
                        ui.expired.insert(acc_id, (e.message, e.remediation));
                    }
                    Ok(Err(e)) => {
                        this.vm.banner_error = Some((e.message, e.remediation));
                    }
                    Err(e) => {
                        this.vm.banner_error = Some((e.to_string(), None));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Lists databases and jump hosts with the account's CLI sign-in. Read-only.
    pub(super) fn discover_cloud_account(&mut self, acc: CloudAccount, cx: &mut Context<Self>) {
        if self.vm.cloud.loading {
            return;
        }
        let acc_id = acc.id;
        let clouds = self.services.clouds.clone();
        let handle = self.tokio.clone();
        self.vm.cloud.loading = true;
        self.vm.cloud.discovered_dbs.clear();
        self.vm.cloud.discovered_jumps.clear();
        self.vm.cloud.permission_warning = None;
        let ui = cx.default_global::<ConnectionsUi>();
        ui.discovery_account = Some(acc_id);
        ui.picked = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    let dp = clouds.discovery_provider(acc.provider);
                    let dbs = dp.discover_databases(&acc, None).await?;
                    let jumps = dp.discover_jump_targets(&acc, None).await?;
                    Ok::<_, ds_domain::AppError>((dbs, jumps))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.vm.cloud.loading = false;
                match res {
                    Ok(Ok((dbs, jumps))) => {
                        this.vm.cloud.discovered_dbs = dbs.items;
                        this.vm.cloud.discovered_jumps = jumps.items;
                        this.vm.cloud.permission_warning =
                            dbs.permission_warning.or(jumps.permission_warning);
                    }
                    Ok(Err(e)) if e.category == ErrorCategory::AuthExpired => {
                        this.vm.cloud.verified_identities.remove(&acc_id);
                        cx.default_global::<ConnectionsUi>()
                            .expired
                            .insert(acc_id, (e.message, e.remediation));
                    }
                    Ok(Err(e)) => {
                        if e.category == ErrorCategory::PermissionDenied {
                            this.vm.cloud.permission_warning = Some(e.message.clone());
                        }
                        this.vm.banner_error = Some((e.message, e.remediation));
                    }
                    Err(e) => {
                        this.vm.banner_error = Some((e.to_string(), None));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl StudioShell {
    pub(super) fn render_cloud_accounts(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens;
        let ui = cx
            .try_global::<ConnectionsUi>()
            .cloned()
            .unwrap_or_default();

        let new_button = div()
            .flex()
            .gap(px(8.0))
            .child(
                icon_label_button(
                    t,
                    ButtonTone::Secondary,
                    ButtonSize::Medium,
                    IconName::Cloud,
                    "Find in the cloud",
                    false,
                )
                .id("conn-find-cloud")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_cloud_picker(cx);
                })),
            )
            .child(
                icon_label_button(
                    t,
                    ButtonTone::Primary,
                    ButtonSize::Medium,
                    IconName::Plus,
                    "New connection",
                    false,
                )
                .id("conn-new")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_wizard_with_draft(ConnectionWizardDraft::default(), window, cx);
                })),
            )
            .into_any_element();

        let column = page_column()
            .child(page_header(
                t,
                "Connections",
                "Databases saved on this Mac and the cloud accounts used to reach them.",
                Some(new_button),
            ))
            .child(self.render_profile_grid(t, &ui, cx))
            .child(self.render_cloud_section(t, &ui, cx));

        page_scroll("cloud-scroll", column)
    }

    fn render_profile_grid(
        &self,
        t: &AstryxTokens,
        ui: &ConnectionsUi,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.vm.profiles.is_empty() {
            return empty_state(
                t,
                IconName::Database,
                "No connections yet",
                "Add a database to start asking questions about it. Passwords are kept for the session only unless you choose the macOS Keychain.",
            )
            .child(
                icon_label_button(
                    t,
                    ButtonTone::Secondary,
                    ButtonSize::Medium,
                    IconName::Plus,
                    "New connection",
                    false,
                )
                .id("conn-new-empty")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_wizard_with_draft(ConnectionWizardDraft::default(), window, cx);
                })),
            )
            .child(
                icon_label_button(
                    t,
                    ButtonTone::Ghost,
                    ButtonSize::Medium,
                    IconName::Cloud,
                    "Find in the cloud",
                    false,
                )
                .id("conn-find-cloud-empty")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_cloud_picker(cx);
                })),
            );
        }
        let mut grid = div().grid().grid_cols(2).gap(px(12.0));
        for p in &self.vm.profiles {
            grid = grid.child(self.render_profile_card(t, p, ui.confirm_delete == Some(p.id), cx));
        }
        grid
    }

    fn render_profile_card(
        &self,
        t: &AstryxTokens,
        p: &ConnectionProfile,
        confirming: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let pid = p.id;
        let connected = self.vm.active_profile_ids.contains(&pid);
        let target = if p.engine.is_file_based() {
            format!(
                "{} · {}",
                p.engine.display_name(),
                p.sqlite_path
                    .as_ref()
                    .map(|s| s.display().to_string())
                    .unwrap_or_default()
            )
        } else if p.host.contains(':') {
            format!("{} · [{}]:{}", p.engine.display_name(), p.host, p.port)
        } else {
            format!("{} · {}:{}", p.engine.display_name(), p.host, p.port)
        };

        let prof_connect = p.clone();
        let prof_open = p.clone();
        let prof_check = p.clone();
        let prof_edit = p.clone();
        let prof_delete = p.clone();

        let connecting = self.vm.connecting.get(&pid).cloned();
        let status = match &connecting {
            Some(progress) => connecting_status(t, progress.as_ref()),
            None => div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .size(px(8.0))
                        .rounded_full()
                        .when(connected, |el| el.bg(t.success))
                        .when(!connected, |el| {
                            el.border_1().border_color(t.text_secondary)
                        }),
                )
                .child(
                    div()
                        .text_size(px(type_scale::CAPTION))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_secondary)
                        .child(if connected {
                            "Connected"
                        } else {
                            "Not connected"
                        }),
                ),
        };

        let top = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(status)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(div().mr(px(4.0)).child(env_badge(t, p.environment)))
                    .child(
                        icon_button_base(t, false)
                            .id(SharedString::from(format!("conn-edit-{pid}")))
                            .child(lucide(IconName::Pencil, 14.0, t.text_secondary))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_wizard_for_profile(&prof_edit, window, cx);
                            })),
                    )
                    .child(
                        icon_button_base(t, confirming)
                            .id(SharedString::from(format!("conn-del-{pid}")))
                            .child(lucide(IconName::Trash, 14.0, t.text_secondary))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.default_global::<ConnectionsUi>().confirm_delete = Some(pid);
                                cx.notify();
                            })),
                    ),
            );

        let mut details = div().flex().flex_wrap().items_center().gap(px(8.0)).child(
            div()
                .text_size(px(type_scale::SMALL))
                .text_color(t.text_secondary)
                .child(route_summary(p)),
        );
        if p.readonly {
            details = details.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .h(px(20.0))
                    .px(px(8.0))
                    .rounded_full()
                    .bg(t.surface_raised)
                    .text_size(px(type_scale::CAPTION))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_secondary)
                    .child(lucide(IconName::Lock, 11.0, t.text_secondary))
                    .child("Read-only"),
            );
        }

        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(
                icon_label_button(
                    t,
                    ButtonTone::Secondary,
                    ButtonSize::Small,
                    if connected {
                        IconName::Unplug
                    } else {
                        IconName::Plug
                    },
                    if connecting.is_some() {
                        "Connecting…"
                    } else if connected {
                        "Disconnect"
                    } else {
                        "Connect"
                    },
                    connecting.is_some(),
                )
                .id(SharedString::from(format!("conn-toggle-{pid}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.vm.connecting.contains_key(&pid) {
                        return;
                    }
                    if this.vm.active_profile_ids.contains(&pid) {
                        this.disconnect_profile(pid, cx);
                    } else {
                        this.connect_profile(prof_connect.clone(), cx);
                    }
                })),
            )
            .child(
                icon_label_button(
                    t,
                    ButtonTone::Ghost,
                    ButtonSize::Small,
                    IconName::Table2,
                    "Open in Data & SQL",
                    false,
                )
                .id(SharedString::from(format!("conn-open-{pid}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.vm.selected_profile_id = Some(pid);
                    if this.vm.active_profile_ids.contains(&pid) {
                        this.vm.route = Some(AppRoute::Workspace);
                        cx.notify();
                    } else {
                        this.connect_profile(prof_open.clone(), cx);
                    }
                })),
            )
            .child(
                icon_label_button(
                    t,
                    ButtonTone::Ghost,
                    ButtonSize::Small,
                    IconName::Stethoscope,
                    "Check connection",
                    false,
                )
                .id(SharedString::from(format!("conn-check-{pid}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.set_global(DiagnosticsOrigin { from_wizard: false });
                    this.run_diagnostics_for_profile(prof_check.clone(), None, cx);
                })),
            );

        let mut card = card_surface(t)
            .gap(px(10.0))
            .shadow(t.shadow_low())
            .child(top)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .min_w_0()
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(type_scale::HEADING_3))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child(p.name.clone()),
                    )
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_secondary)
                            .child(target),
                    ),
            )
            .child(details)
            .child(actions);

        if confirming {
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.danger_bg)
                    .child(
                        div()
                            .text_size(px(type_scale::SMALL))
                            .line_height(px(18.0))
                            .text_color(t.danger)
                            .child(delete_confirm_copy(p)),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                soft_button(
                                    t,
                                    ButtonTone::Ghost,
                                    ButtonSize::Small,
                                    "Cancel",
                                    false,
                                )
                                .id(SharedString::from(format!("conn-del-cancel-{pid}")))
                                .on_click(cx.listener(
                                    |_, _, _, cx| {
                                        cx.default_global::<ConnectionsUi>().confirm_delete = None;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                soft_button(
                                    t,
                                    ButtonTone::Destructive,
                                    ButtonSize::Small,
                                    "Delete",
                                    false,
                                )
                                .id(SharedString::from(format!("conn-del-confirm-{pid}")))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        cx.default_global::<ConnectionsUi>().confirm_delete = None;
                                        this.delete_profile(prof_delete.clone(), cx);
                                    },
                                )),
                            ),
                    ),
            );
        }
        card
    }

    // -------------------------------------------------------------------------
    // Cloud accounts and discovery
    // -------------------------------------------------------------------------

    fn render_cloud_section(
        &self,
        t: &AstryxTokens,
        ui: &ConnectionsUi,
        cx: &mut Context<Self>,
    ) -> Div {
        let sel = self
            .vm
            .cloud
            .selected_provider
            .unwrap_or(CloudProvider::Aws);
        let labels = account_field_labels(sel);

        let providers = div().flex().gap(px(8.0)).children(
            [CloudProvider::Aws, CloudProvider::Gcp, CloudProvider::Azure]
                .into_iter()
                .map(|prov| {
                    select_pill(t, provider_short(prov), sel == prov)
                        .id(SharedString::from(format!("cprov-{prov:?}")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.vm.cloud.selected_provider = Some(prov);
                            cx.notify();
                        }))
                }),
        );

        let link_card = card_surface(t)
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(section_header(t, "Link an account"))
                    .child(providers),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(12.0))
                    .child(field(
                        t,
                        labels[0].0,
                        Some(labels[0].1),
                        Input::new(&self.cloud_name),
                    ))
                    .child(field(
                        t,
                        labels[1].0,
                        Some(labels[1].1),
                        Input::new(&self.cloud_selector),
                    ))
                    .child(field(
                        t,
                        labels[2].0,
                        Some(labels[2].1),
                        Input::new(&self.cloud_scope),
                    ))
                    .child(field(
                        t,
                        labels[3].0,
                        Some(labels[3].1),
                        Input::new(&self.cloud_secondary),
                    )),
            )
            .child(
                div().flex().justify_end().child(
                    icon_label_button(
                        t,
                        ButtonTone::Primary,
                        ButtonSize::Medium,
                        IconName::Link,
                        format!("Link {} account", provider_short(sel)),
                        false,
                    )
                    .id("cloud-add-account")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let name = this.cloud_name.read(cx).value().to_string();
                        let selector = this.cloud_selector.read(cx).value().to_string();
                        let scope = this.cloud_scope.read(cx).value().to_string();
                        let sec = this.cloud_secondary.read(cx).value().to_string();
                        let acc = CloudAccount {
                            id: Uuid::new_v4(),
                            provider: sel,
                            display_name: if name.trim().is_empty() {
                                format!("{} account", sel.display_name())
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
                        match this.services.repo.upsert_cloud_account(&acc) {
                            Ok(()) => {
                                for input in [
                                    &this.cloud_name,
                                    &this.cloud_selector,
                                    &this.cloud_scope,
                                    &this.cloud_secondary,
                                ] {
                                    input.update(cx, |i, cx| i.set_value("", window, cx));
                                }
                            }
                            Err(e) => {
                                this.vm.banner_error = Some((e.message, e.remediation));
                            }
                        }
                        this.vm.cloud.accounts =
                            this.services.repo.list_cloud_accounts().unwrap_or_default();
                        cx.notify();
                    })),
                ),
            );

        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(section_title(
                t,
                "Cloud accounts",
                Some(
                    "Reuses the sign-in you already have in the AWS, Google Cloud, and Azure CLIs. No cloud passwords or keys are stored.",
                ),
                None,
            ))
            .child(link_card);

        if self.vm.cloud.accounts.is_empty() {
            section = section.child(empty_state(
                t,
                IconName::Cloud,
                "No cloud accounts linked",
                "Link an account to verify who you are signed in as and to discover databases and jump hosts.",
            ));
        } else {
            let mut list = rows_card(t);
            for (i, acc) in self.vm.cloud.accounts.iter().enumerate() {
                list = list.child(self.render_account_row(t, ui, i == 0, acc, cx));
            }
            section = section.child(list);
        }

        section.child(self.render_discovery(t, ui, cx))
    }

    pub(super) fn account_state(&self, ui: &ConnectionsUi, acc: &CloudAccount) -> AccountState {
        if ui.verifying.contains(&acc.id) {
            return AccountState::Verifying;
        }
        if let Some((msg, _)) = ui.expired.get(&acc.id) {
            return AccountState::Expired(msg.clone());
        }
        match self.vm.cloud.verified_identities.get(&acc.id) {
            Some(info) if info.expires_at.is_some_and(|at| at <= Utc::now()) => {
                AccountState::Expired("The sign-in for this account has expired.".into())
            }
            Some(info) => AccountState::Verified(info.clone()),
            None => AccountState::Unverified,
        }
    }

    fn render_account_row(
        &self,
        t: &AstryxTokens,
        ui: &ConnectionsUi,
        first: bool,
        acc: &CloudAccount,
        cx: &mut Context<Self>,
    ) -> Div {
        let acc_id = acc.id;
        let state = self.account_state(ui, acc);
        let verifying = matches!(state, AccountState::Verifying);

        let (pill, detail, extra): (AnyElement, String, Option<AnyElement>) = match &state {
            AccountState::Verifying => (
                status_pill(t, "◌ Verifying…", SemanticTone::Accent).into_any_element(),
                format!(
                    "Asking the {} CLI who is signed in…",
                    provider_short(acc.provider)
                ),
                None,
            ),
            AccountState::Expired(msg) => (
                status_pill(t, "△ Session expired", SemanticTone::Warning).into_any_element(),
                msg.clone(),
                Some(
                    div()
                        .mt(px(6.0))
                        .child(expired_sign_in_banner(t, acc, None, "cexp", cx))
                        .into_any_element(),
                ),
            ),
            AccountState::Verified(info) => {
                let mut line = format!(
                    "Signed in as {} · via {}",
                    info.principal,
                    auth_source_label(info)
                );
                if let Some(scope) = &info.account_or_project {
                    line.push_str(&format!(" · {scope}"));
                }
                if let Some(at) = info.expires_at {
                    line.push_str(&format!(" · expires {}", at.format("%d/%m/%Y %H:%M UTC")));
                }
                let adc_hint = (info.provider == CloudProvider::Gcp
                    && info.auth_source.contains("gcloud CLI only"))
                .then(|| {
                    div()
                        .mt(px(4.0))
                        .text_size(px(type_scale::CAPTION))
                        .text_color(t.text_secondary)
                        .child("Cloud SQL Auth Proxy routes also need `gcloud auth application-default login`.")
                        .into_any_element()
                });
                (
                    status_pill(t, "✓ Verified", SemanticTone::Success).into_any_element(),
                    line,
                    adc_hint,
                )
            }
            AccountState::Unverified => (
                status_pill(t, "Not verified", SemanticTone::Neutral).into_any_element(),
                format!(
                    "{} · {}",
                    if acc.profile_selector.is_empty() {
                        "Default sign-in".to_string()
                    } else {
                        acc.profile_selector.clone()
                    },
                    "Verify to see who is signed in"
                ),
                None,
            ),
        };

        let acc_verify = acc.clone();
        let acc_discover = acc.clone();
        let verify = icon_label_button(
            t,
            ButtonTone::Secondary,
            ButtonSize::Small,
            IconName::ShieldCheck,
            "Verify",
            verifying,
        )
        .id(SharedString::from(format!("cverify-{acc_id}")))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.verify_cloud_account(acc_verify.clone(), cx);
        }));

        let discover = icon_label_button(
            t,
            ButtonTone::Secondary,
            ButtonSize::Small,
            IconName::ScanSearch,
            "Discover",
            self.vm.cloud.loading,
        )
        .id(SharedString::from(format!("cdisc-{acc_id}")))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.discover_cloud_account(acc_discover.clone(), cx);
        }));

        let unlink = soft_button(t, ButtonTone::Ghost, ButtonSize::Small, "Unlink", false)
            .id(SharedString::from(format!("cunlink-{acc_id}")))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.default_global::<ConnectionsUi>().confirm_unlink = Some(acc_id);
                cx.notify();
            }));

        let mut row = div()
            .flex()
            .flex_col()
            .px(px(16.0))
            .py(px(12.0))
            .when(!first, |el| el.border_t_1().border_color(t.border_subtle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(monogram(t, provider_monogram(acc.provider), 32.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(type_scale::LABEL))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text_primary)
                                            .child(acc.display_name.clone()),
                                    )
                                    .child(pill),
                            )
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(t.text_secondary)
                                    .child(detail),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .gap(px(6.0))
                            .child(verify)
                            .child(discover)
                            .child(unlink),
                    ),
            )
            .when_some(extra, |el, e| el.child(div().pl(px(44.0)).child(e)));

        if ui.confirm_unlink == Some(acc_id) {
            let users = self
                .vm
                .profiles
                .iter()
                .filter(|p| p.cloud_account_id == Some(acc_id))
                .count();
            row = row.child(
                div()
                    .mt(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.warning_bg)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(type_scale::LABEL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.warning)
                            .child(lucide(IconName::TriangleAlert, 14.0, t.warning))
                            .child(format!("Unlink '{}'?", acc.display_name)),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::SMALL))
                            .line_height(px(18.0))
                            .text_color(t.warning)
                            .child(if users == 0 {
                                "No saved connection uses this account. Your sign-in in the CLI is not changed.".to_string()
                            } else {
                                format!(
                                    "{users} saved connection{} use{} this account and will not be able to resolve its cloud identity until you link it again. Your sign-in in the CLI is not changed.",
                                    if users == 1 { "" } else { "s" },
                                    if users == 1 { "s" } else { "" }
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                soft_button(t, ButtonTone::Ghost, ButtonSize::Small, "Cancel", false)
                                    .id(SharedString::from(format!("cunlink-cancel-{acc_id}")))
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.default_global::<ConnectionsUi>().confirm_unlink = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                soft_button(
                                    t,
                                    ButtonTone::Destructive,
                                    ButtonSize::Small,
                                    "Unlink account",
                                    false,
                                )
                                .id(SharedString::from(format!("cunlink-confirm-{acc_id}")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let ui = cx.default_global::<ConnectionsUi>();
                                    ui.confirm_unlink = None;
                                    ui.expired.remove(&acc_id);
                                    if let Err(e) = this.services.repo.delete_cloud_account(acc_id) {
                                        this.vm.banner_error = Some((e.message, e.remediation));
                                    }
                                    this.vm.cloud.verified_identities.remove(&acc_id);
                                    this.vm.cloud.accounts =
                                        this.services.repo.list_cloud_accounts().unwrap_or_default();
                                    cx.notify();
                                })),
                            ),
                    ),
            );
        }
        row
    }

    fn render_discovery(
        &self,
        t: &AstryxTokens,
        ui: &ConnectionsUi,
        cx: &mut Context<Self>,
    ) -> Div {
        let cloud = &self.vm.cloud;
        let account = ui
            .discovery_account
            .and_then(|id| cloud.accounts.iter().find(|a| a.id == id))
            .cloned();
        let nothing = cloud.discovered_dbs.is_empty() && cloud.discovered_jumps.is_empty();
        if !cloud.loading && nothing && cloud.permission_warning.is_none() && account.is_none() {
            return div();
        }

        let mut section = div().flex().flex_col().gap(px(12.0)).child(section_title(
            t,
            "Discovered resources",
            Some(&match &account {
                Some(a) => format!(
                    "Found with {}. Pick one to start a new connection; nothing is saved until you choose Save.",
                    a.display_name
                ),
                None => "Pick one to start a new connection.".to_string(),
            }),
            None,
        ));

        if cloud.loading {
            section = section.child(state_banner(
                t,
                SemanticTone::Accent,
                "Discovering resources…",
                "Listing databases and jump hosts with your CLI sign-in. Nothing is changed in your cloud account.",
                None,
            ));
            return section;
        }

        if let Some(warn) = &cloud.permission_warning {
            let manual_account = account.clone();
            section = section.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(state_banner(
                        t,
                        SemanticTone::Warning,
                        "Some resources could not be listed",
                        warn.clone(),
                        Some("Your sign-in may lack list permissions. You can still enter a resource ID by hand.".to_string()),
                    ))
                    .child(
                        div().child(
                            icon_label_button(
                                t,
                                ButtonTone::Secondary,
                                ButtonSize::Small,
                                IconName::SquarePen,
                                "Enter a resource ID manually",
                                false,
                            )
                            .id("cloud-manual-resource")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let provider = manual_account
                                    .as_ref()
                                    .map(|a| a.provider)
                                    .or(this.vm.cloud.selected_provider)
                                    .unwrap_or(CloudProvider::Aws);
                                let draft = manual_resource_draft(provider, manual_account.as_ref());
                                this.open_wizard_with_draft(draft, window, cx);
                            })),
                        ),
                    ),
            );
        }

        if nothing {
            if cloud.permission_warning.is_none() {
                section = section.child(empty_state(
                    t,
                    IconName::ScanSearch,
                    "Nothing found",
                    "No databases or jump hosts were listed for this account. Check the project, region, or subscription, then discover again.",
                ));
            }
            return section;
        }

        if !cloud.discovered_dbs.is_empty() {
            let mut list = rows_card(t);
            for (i, r) in cloud.discovered_dbs.iter().enumerate() {
                let draft = draft_from_database(r, account.as_ref());
                list = list.child(resource_row(
                    t,
                    i == 0,
                    IconName::Database,
                    r,
                    format!(
                        "{} · {} · {}",
                        r.engine_hint.as_deref().unwrap_or("Database"),
                        match (&r.host, r.port) {
                            (Some(h), Some(p)) => format!("{h}:{p}"),
                            (Some(h), None) => h.clone(),
                            _ => "No endpoint listed".to_string(),
                        },
                        r.region_or_zone.as_deref().unwrap_or("Region not listed")
                    ),
                    icon_label_button(
                        t,
                        ButtonTone::Secondary,
                        ButtonSize::Small,
                        IconName::Plus,
                        "Use",
                        false,
                    )
                    .id(SharedString::from(format!("cdb-use-{i}")))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_wizard_with_draft(draft.clone(), window, cx);
                    }))
                    .into_any_element(),
                ));
            }
            section = section.child(section_header(t, "Databases")).child(list);
        }

        if !cloud.discovered_jumps.is_empty() {
            let mut list = rows_card(t);
            for (i, r) in cloud.discovered_jumps.iter().enumerate() {
                let draft = draft_from_jump(r, account.as_ref());
                let kind = match r.resource_kind {
                    DiscoveredResourceKind::SsmManagedNode => "SSM managed node",
                    DiscoveredResourceKind::BastionOrJumpHost => "Bastion or jump host",
                    DiscoveredResourceKind::DatabaseInstance
                    | DiscoveredResourceKind::DatabaseCluster => "Database",
                };
                list = list.child(resource_row(
                    t,
                    i == 0,
                    IconName::Route,
                    r,
                    format!(
                        "{kind} · {} · {}",
                        r.resource_id,
                        r.region_or_zone.as_deref().unwrap_or("Region not listed")
                    ),
                    icon_label_button(
                        t,
                        ButtonTone::Secondary,
                        ButtonSize::Small,
                        IconName::Route,
                        "Use as route",
                        false,
                    )
                    .id(SharedString::from(format!("cjump-use-{i}")))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_wizard_with_draft(draft.clone(), window, cx);
                    }))
                    .into_any_element(),
                ));
            }
            section = section.child(section_header(t, "Jump hosts")).child(list);
        }
        section
    }
}

/// One discovered resource: icon, name, details, a Private or Public text pill, and an action.
pub(super) fn resource_row(
    t: &AstryxTokens,
    first: bool,
    icon: IconName,
    r: &DiscoveredResource,
    detail: String,
    action: AnyElement,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .px(px(16.0))
        .py(px(12.0))
        .when(!first, |el| el.border_t_1().border_color(t.border_subtle))
        .child(lucide(icon, 16.0, t.text_secondary))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(type_scale::LABEL))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text_primary)
                                .child(r.display_name.clone()),
                        )
                        .child(if r.private_only {
                            status_pill(t, "Private", SemanticTone::Neutral)
                        } else {
                            status_pill(t, "Public", SemanticTone::Warning)
                        }),
                )
                .child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(type_scale::MONO_FAMILY)
                        .text_size(px(type_scale::CAPTION))
                        .text_color(t.text_secondary)
                        .child(detail),
                )
                .when_some(r.notes.clone(), |el, n| {
                    el.child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(t.text_secondary)
                            .child(n),
                    )
                }),
        )
        .child(action)
}

#[cfg(test)]
mod tests {
    use super::{
        azure_bastion_parts, connecting_text, delete_confirm_copy, draft_from_database,
        engine_from_hint, route_summary, sign_in_command,
    };
    use crate::state::TransportKindChoice;
    use ds_domain::{
        CloudProvider, ConnectionProfile, DiscoveredResource, DiscoveredResourceKind, EngineKind,
        Environment,
    };

    #[test]
    fn engine_hints_map_to_engines() {
        assert_eq!(
            engine_from_hint(Some("aurora-postgresql")),
            Some(EngineKind::Postgres)
        );
        assert_eq!(engine_from_hint(Some("MYSQL_8_0")), Some(EngineKind::Mysql));
        assert_eq!(engine_from_hint(Some("mariadb")), Some(EngineKind::MariaDb));
        assert_eq!(engine_from_hint(Some("sqlserver-ex")), None);
        assert_eq!(engine_from_hint(None), None);
    }

    #[test]
    fn azure_ids_split_into_group_and_name() {
        let (rg, name) = azure_bastion_parts(
            "/subscriptions/0000/resourceGroups/rg-data/providers/Microsoft.Network/bastionHosts/bastion-1",
        );
        assert_eq!(rg, "rg-data");
        assert_eq!(name, "bastion-1");
    }

    #[test]
    fn cloud_sql_resources_use_the_proxy_route() {
        let r = DiscoveredResource {
            provider: CloudProvider::Gcp,
            resource_id: "acme:europe-west2:orders".into(),
            display_name: "orders".into(),
            resource_kind: DiscoveredResourceKind::DatabaseInstance,
            engine_hint: Some("POSTGRES_16".into()),
            host: Some("10.0.0.3".into()),
            port: None,
            region_or_zone: Some("europe-west2".into()),
            private_only: true,
            notes: None,
        };
        let d = draft_from_database(&r, None);
        assert_eq!(d.engine, EngineKind::Postgres);
        assert_eq!(d.port, "5432");
        assert_eq!(d.transport_kind, TransportKindChoice::GcpCloudSql);
        assert_eq!(d.gcp_connection_name, "acme:europe-west2:orders");
        assert!(d.gcp_private_ip);
    }

    #[test]
    fn route_summary_names_hops_and_tls() {
        let p = ConnectionProfile::new_network(
            "billing-prod",
            EngineKind::Postgres,
            "db.example.com",
            5432,
            "billing",
            "app",
            Environment::Production,
        );
        assert_eq!(route_summary(&p), "Direct · TLS verify full");
    }

    #[test]
    fn delete_copy_mentions_keychain_only_when_a_password_is_saved() {
        let mut p = ConnectionProfile::new_sqlite("local", "/tmp/a.sqlite3".into());
        assert!(!delete_confirm_copy(&p).contains("Keychain"));
        p.remember_secret = true;
        assert!(
            delete_confirm_copy(&p)
                .starts_with("Delete local? Its saved password is removed from Keychain too.")
        );
    }

    #[test]
    fn connecting_text_only_counts_reported_stages() {
        use ds_domain::ConnectProgress;
        assert_eq!(connecting_text(None), "Connecting…");
        let p = ConnectProgress {
            index: 2,
            total: 4,
            label: "Opening SSH tunnel".into(),
        };
        assert_eq!(connecting_text(Some(&p)), "Opening SSH tunnel… 2 of 4");
        let schema = ConnectProgress {
            index: 0,
            total: 0,
            label: "Reading the schema list".into(),
        };
        assert_eq!(connecting_text(Some(&schema)), "Reading the schema list…");
    }

    #[test]
    fn sign_in_commands_name_the_exact_cli_call() {
        use chrono::Utc;
        use ds_domain::CloudAccount;
        let mut acc = CloudAccount {
            id: uuid::Uuid::new_v4(),
            provider: CloudProvider::Aws,
            display_name: "AWS".into(),
            profile_selector: "prod-sso".into(),
            scope_id: None,
            secondary_scope: None,
            credential_ref: None,
            principal_summary: None,
            last_verified_at: None,
            created_at: Utc::now(),
        };
        assert_eq!(sign_in_command(&acc), "aws sso login --profile prod-sso");
        acc.profile_selector = String::new();
        assert_eq!(sign_in_command(&acc), "aws sso login --profile default");
        acc.provider = CloudProvider::Gcp;
        assert_eq!(sign_in_command(&acc), "gcloud auth login");
        acc.provider = CloudProvider::Azure;
        assert_eq!(sign_in_command(&acc), "az login");
    }
}
