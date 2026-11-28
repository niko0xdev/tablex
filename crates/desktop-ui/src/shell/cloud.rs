//! Connections page: saved connection profiles as soft cards, then linked cloud accounts and
//! the resources discovered through them.

use super::data::{page_button, tint_pill};
use super::diagnostics::DiagnosticsOrigin;
use super::explorer::env_pill;
use super::settings::{ensure_placeholder, field, icon_label_button, select_pill};
use super::*;
use ds_design_system::{ButtonSize, ButtonTone, sizes, type_scale};
use ds_domain::{
    CloudIdentityInfo, ConnectProgress, DiscoveredResource, ErrorCategory, TransportHop,
};
use gpui_kit::{Div, Global};
use std::collections::{HashMap, HashSet};

/// Page-local state for confirmations and in-flight cloud checks, shared with the cloud dialog.
#[derive(Default, Clone)]
pub(super) struct ConnectionsUi {
    pub(super) confirm_delete: Option<Uuid>,
    /// The profile whose More menu is open.
    pub(super) menu_open: Option<Uuid>,
    /// The "Link an account" form is open.
    pub(super) link_open: bool,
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
    Expired,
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
                    "{} has ended, so Discover is paused. Sign in again in Terminal with this command, then choose Verify:",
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

pub(super) fn hop_name(h: &TransportHop) -> &'static str {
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
        ensure_placeholder(&self.profile_search_input, "Search connections", cx);
        let query = self
            .profile_search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();

        let header = div()
            .flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap(px(10.0))
            .pt(px(16.0))
            .pr(px(20.0))
            .pb(px(12.0))
            .pl(px(24.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.0))
                    .text_size(px(type_scale::HEADING_1))
                    .line_height(px(28.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child("Connections"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .w(px(240.0))
                    .h(px(sizes::ELEMENT_MD))
                    .px(px(10.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.surface_raised)
                    .child(lucide(IconName::Search, 14.0, t.text_muted))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.profile_search_input)
                                .appearance(false)
                                .px_0()
                                .text_size(px(type_scale::BODY)),
                        ),
                    ),
            )
            .child(
                page_button(
                    t,
                    ButtonTone::Secondary,
                    Some(IconName::Cloud),
                    "Find in the cloud",
                    sizes::ELEMENT_MD,
                    false,
                )
                .text_size(px(type_scale::BODY))
                .id("conn-find-cloud")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_cloud_picker(cx);
                })),
            )
            .child(
                page_button(
                    t,
                    ButtonTone::Primary,
                    Some(IconName::Plus),
                    "New connection",
                    sizes::ELEMENT_MD,
                    false,
                )
                .text_size(px(type_scale::BODY))
                .id("conn-new")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_wizard_with_draft(ConnectionWizardDraft::default(), window, cx);
                })),
            );

        let mut body = div()
            .id("cloud-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(28.0))
            .pt(px(4.0))
            .pr(px(20.0))
            .pb(px(24.0))
            .pl(px(24.0))
            .overflow_y_scroll();
        if self.vm.profiles.is_empty() {
            body = body.child(self.render_connections_empty(t, cx));
            if !self.vm.cloud.accounts.is_empty() || ui.link_open {
                body = body.child(self.render_cloud_section(t, &ui, cx));
            }
        } else {
            body = body
                .child(self.render_profile_grid(t, &ui, &query, cx))
                .child(self.render_cloud_section(t, &ui, cx));
        }

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(t.surface)
            .child(header)
            .child(body)
    }

    /// First run: a large title, a short promise, and three ways to add a database.
    fn render_connections_empty(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> Div {
        let card = |id: &'static str, icon: IconName, title: &'static str, body: &'static str| {
            let hover = t.surface_hover;
            div()
                .id(id)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(16.0))
                .rounded(px(radii::CONTAINER))
                .border_1()
                .border_color(t.border)
                .bg(t.surface)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(
                    div()
                        .size(px(32.0))
                        .rounded(px(radii::ELEMENT))
                        .bg(t.surface_raised)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(lucide(icon, 16.0, t.text_primary)),
                )
                .child(
                    div()
                        .text_size(px(type_scale::HEADING_3))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(type_scale::CODE))
                        .line_height(px(18.0))
                        .text_color(t.text_secondary)
                        .child(body),
                )
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(24.0))
            .pt(px(24.0))
            .pb(px(48.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.0))
                    .max_w(px(520.0))
                    .child(
                        div()
                            .size(px(44.0))
                            .rounded_full()
                            .bg(t.surface_raised)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(lucide(IconName::Database, 20.0, t.text_primary)),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::DISPLAY))
                            .line_height(px(38.0))
                            .text_color(t.text_primary)
                            .child("No connections yet"),
                    )
                    .child(
                        div()
                            .text_center()
                            .text_size(px(type_scale::BODY))
                            .text_color(t.text_secondary)
                            .child("Add a database to start asking questions about it. Passwords go to your Keychain, never to the agent."),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .max_w(px(760.0))
                    .grid()
                    .grid_cols(3)
                    .gap(px(12.0))
                    .child(
                        card(
                            "conn-empty-network",
                            IconName::Database,
                            "PostgreSQL or MySQL",
                            "Paste a connection string or fill in host and port. Works with SSH tunnels.",
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_wizard_with_draft(ConnectionWizardDraft::default(), window, cx);
                        })),
                    )
                    .child(
                        card(
                            "conn-empty-sqlite",
                            IconName::HardDrive,
                            "SQLite file",
                            "Open a .db or .sqlite file on this Mac. Nothing leaves the file.",
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_connection_wizard(Some(EngineKind::Sqlite), window, cx);
                        })),
                    )
                    .child(
                        card(
                            "conn-empty-cloud",
                            IconName::Cloud,
                            "Find in the cloud",
                            "Discover RDS, Cloud SQL, and Azure databases through a signed-in CLI.",
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_cloud_picker(cx);
                        })),
                    ),
            )
    }

    fn render_profile_grid(
        &self,
        t: &AstryxTokens,
        ui: &ConnectionsUi,
        query: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let shown: Vec<&ConnectionProfile> = self
            .vm
            .profiles
            .iter()
            .filter(|p| {
                query.is_empty()
                    || p.name.to_ascii_lowercase().contains(query)
                    || p.host.to_ascii_lowercase().contains(query)
                    || p.database.to_ascii_lowercase().contains(query)
            })
            .collect();
        if shown.is_empty() {
            return div()
                .flex_shrink_0()
                .text_size(px(type_scale::CODE))
                .text_color(t.text_secondary)
                .child(format!("No connections match \u{201c}{query}\u{201d}."));
        }
        let mut grid = div().flex_shrink_0().grid().grid_cols(3).gap(px(12.0));
        for p in shown {
            grid = grid.child(self.render_profile_card(t, p, ui, cx));
        }
        grid
    }

    fn render_profile_card(
        &self,
        t: &AstryxTokens,
        p: &ConnectionProfile,
        ui: &ConnectionsUi,
        cx: &mut Context<Self>,
    ) -> Div {
        let pid = p.id;
        let connected = self.vm.active_profile_ids.contains(&pid);
        let connecting = self.vm.connecting.get(&pid).cloned();
        let confirming = ui.confirm_delete == Some(pid);
        let menu_open = ui.menu_open == Some(pid);
        let hover = t.surface_hover;

        let prof_connect = p.clone();
        let prof_open = p.clone();
        let prof_check = p.clone();
        let prof_edit = p.clone();
        let prof_delete = p.clone();

        // Identity: monogram, name, environment, engine, and the More menu.
        let identity = div()
            .flex()
            .items_start()
            .gap(px(10.0))
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(36.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.surface_raised)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(type_scale::LABEL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(profile_monogram(&p.name)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(type_scale::HEADING_3))
                                    .line_height(px(20.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child(p.name.clone()),
                            )
                            .child(env_pill(t, p.environment)),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::SMALL))
                            .line_height(px(16.0))
                            .text_color(t.text_secondary)
                            .child(p.engine.display_name()),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("conn-more-{pid}")))
                    .flex_shrink_0()
                    .size(px(28.0))
                    .rounded(px(radii::ELEMENT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(menu_open || confirming, |el| el.bg(t.surface_raised))
                    .hover(move |s| s.bg(hover))
                    .child(lucide(IconName::Ellipsis, 16.0, t.text_secondary))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let ui = cx.default_global::<ConnectionsUi>();
                        ui.menu_open = if ui.menu_open == Some(pid) {
                            None
                        } else {
                            Some(pid)
                        };
                        ui.confirm_delete = None;
                        cx.notify();
                    })),
            );

        // Where it points: target and route.
        let target = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .min_w_0()
            .child(
                div()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_family(type_scale::MONO_FAMILY)
                    .text_size(px(type_scale::CODE))
                    .line_height(px(18.0))
                    .text_color(t.text_primary)
                    .child(profile_target(p)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .min_w_0()
                    .text_size(px(type_scale::SMALL))
                    .line_height(px(16.0))
                    .text_color(t.text_secondary)
                    .child(lucide(route_icon(p), 12.0, t.text_secondary))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(route_line(p)),
                    ),
            );

        // Status: connected, not connected, or the connect progress; plus read-only.
        let status = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .min_h(px(22.0))
            .map(|el| match &connecting {
                Some(progress) => el.child(connecting_status(t, progress.as_ref())),
                None if connected => el.child(
                    div()
                        .text_size(px(type_scale::CODE))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.success)
                        .child("\u{25cf} Connected"),
                ),
                None => el.child(
                    div()
                        .text_size(px(type_scale::CODE))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_muted)
                        .child("\u{25cb} Not connected"),
                ),
            })
            .when(p.readonly, |el| {
                el.child(icon_pill(
                    IconName::Lock,
                    "Read-only",
                    t.surface_raised,
                    t.text_secondary,
                    type_scale::CAPTION,
                    20.0,
                    8.0,
                ))
            });

        let primary_label = if connecting.is_some() {
            "Connecting\u{2026}"
        } else if connected {
            "Disconnect"
        } else {
            "Connect"
        };
        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .pt(px(10.0))
            .border_t_1()
            .border_color(t.border_subtle)
            .child(
                page_button(
                    t,
                    ButtonTone::Secondary,
                    None,
                    primary_label,
                    sizes::ELEMENT_SM,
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
                page_button(
                    t,
                    ButtonTone::Ghost,
                    None,
                    "Open SQL",
                    sizes::ELEMENT_SM,
                    false,
                )
                .id(SharedString::from(format!("conn-open-{pid}")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.vm.selected_profile_id = Some(pid);
                    if this.vm.active_profile_ids.contains(&pid) {
                        this.open_new_sql_tab(pid, window, cx);
                    } else {
                        this.connect_profile(prof_open.clone(), cx);
                    }
                })),
            )
            .child(
                page_button(
                    t,
                    ButtonTone::Ghost,
                    None,
                    "Check connection",
                    sizes::ELEMENT_SM,
                    false,
                )
                .id(SharedString::from(format!("conn-check-{pid}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.set_global(DiagnosticsOrigin { from_wizard: false });
                    this.run_diagnostics_for_profile(prof_check.clone(), None, cx);
                })),
            );

        let mut card = div()
            .relative()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(radii::CONTAINER))
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .child(identity)
            .child(target)
            .child(status)
            .child(actions);

        let popover = |id: String| {
            div()
                .id(SharedString::from(id))
                .absolute()
                .top(px(48.0))
                .right(px(10.0))
                .flex()
                .flex_col()
                .rounded(px(radii::PANEL))
                .bg(t.popover)
                .shadow(t.shadow_high())
                .on_mouse_down_out(cx.listener(|_, _, _, cx| {
                    let ui = cx.default_global::<ConnectionsUi>();
                    ui.menu_open = None;
                    cx.notify();
                }))
        };
        if menu_open && !confirming {
            let item = |id: String, icon: IconName, label: &'static str, fg: gpui_kit::Hsla| {
                div()
                    .id(SharedString::from(id))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(32.0))
                    .px(px(10.0))
                    .rounded(px(radii::ELEMENT))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .text_size(px(type_scale::LABEL))
                    .text_color(fg)
                    .child(lucide(icon, 14.0, fg))
                    .child(label)
            };
            card = card.child(gpui_kit::deferred(
                popover(format!("conn-menu-{pid}"))
                    .w(px(200.0))
                    .p(px(6.0))
                    .child(
                        item(
                            format!("conn-edit-{pid}"),
                            IconName::Pencil,
                            "Edit connection",
                            t.text_primary,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                cx.default_global::<ConnectionsUi>().menu_open = None;
                                this.open_wizard_for_profile(&prof_edit, window, cx);
                            },
                        )),
                    )
                    .child(
                        item(
                            format!("conn-del-{pid}"),
                            IconName::Trash,
                            "Delete\u{2026}",
                            t.danger,
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            let ui = cx.default_global::<ConnectionsUi>();
                            ui.menu_open = None;
                            ui.confirm_delete = Some(pid);
                            cx.notify();
                        })),
                    ),
            ));
        }
        if confirming {
            card = card.child(gpui_kit::deferred(
                popover(format!("conn-del-pop-{pid}"))
                    .w(px(300.0))
                    .gap(px(12.0))
                    .p(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(type_scale::HEADING_3))
                                    .line_height(px(20.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child(format!("Delete {}?", p.name)),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::CODE))
                                    .line_height(px(18.0))
                                    .text_color(t.text_secondary)
                                    .child(delete_confirm_copy(p)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                page_button(
                                    t,
                                    ButtonTone::Secondary,
                                    None,
                                    "Cancel",
                                    sizes::ELEMENT_MD,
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
                                page_button(
                                    t,
                                    ButtonTone::Primary,
                                    Some(IconName::Trash),
                                    "Delete",
                                    sizes::ELEMENT_MD,
                                    false,
                                )
                                .bg(t.danger)
                                .text_color(t.on_accent)
                                .id(SharedString::from(format!("conn-del-confirm-{pid}")))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        cx.default_global::<ConnectionsUi>().confirm_delete = None;
                                        this.delete_profile(prof_delete.clone(), cx);
                                    },
                                )),
                            ),
                    ),
            ));
        }
        card
    }

    // -------------------------------------------------------------------------
    // Cloud accounts
    // -------------------------------------------------------------------------

    fn render_cloud_section(
        &self,
        t: &AstryxTokens,
        ui: &ConnectionsUi,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut section = div().flex().flex_shrink_0().flex_col().gap(px(10.0)).child(
            div()
                .flex()
                .items_end()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(type_scale::HEADING_2))
                                .line_height(px(24.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child("Cloud accounts"),
                        )
                        .child(
                            div()
                                .text_size(px(type_scale::CODE))
                                .line_height(px(18.0))
                                .text_color(t.text_secondary)
                                .child("Used to discover databases and to sign in to cloud proxies. Each account signs in through its own CLI; no keys are stored here."),
                        ),
                )
                .child(
                    page_button(
                        t,
                        ButtonTone::Ghost,
                        Some(if ui.link_open {
                            IconName::X
                        } else {
                            IconName::Link
                        }),
                        if ui.link_open {
                            "Close"
                        } else {
                            "Link account"
                        },
                        sizes::ELEMENT_SM,
                        false,
                    )
                    .id("cloud-link-toggle")
                    .on_click(cx.listener(|_, _, _, cx| {
                        let ui = cx.default_global::<ConnectionsUi>();
                        ui.link_open = !ui.link_open;
                        cx.notify();
                    })),
                ),
        );

        if ui.link_open {
            section = section.child(self.render_link_account(t, cx));
        }

        if self.vm.cloud.accounts.is_empty() {
            if !ui.link_open {
                section = section.child(
                    div()
                        .px(px(14.0))
                        .py(px(12.0))
                        .rounded(px(radii::CONTAINER))
                        .border_1()
                        .border_color(t.border)
                        .text_size(px(type_scale::CODE))
                        .text_color(t.text_secondary)
                        .child("No cloud accounts linked. Link one to discover databases and jump hosts through its CLI."),
                );
            }
        } else {
            let mut list = div()
                .flex()
                .flex_col()
                .rounded(px(radii::CONTAINER))
                .border_1()
                .border_color(t.border)
                .overflow_hidden();
            for (i, acc) in self.vm.cloud.accounts.iter().enumerate() {
                list = list.child(self.render_account_row(t, ui, i == 0, acc, cx));
            }
            section = section.child(list);
        }
        section
    }

    /// The link form, opened from "Link account": provider, then the four CLI fields.
    fn render_link_account(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> Div {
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
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .p(px(16.0))
            .rounded(px(radii::CONTAINER))
            .border_1()
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(type_scale::HEADING_3))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child("Link an account"),
                    )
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
                    page_button(
                        t,
                        ButtonTone::Primary,
                        Some(IconName::Link),
                        format!("Link {} account", provider_short(sel)),
                        sizes::ELEMENT_MD,
                        false,
                    )
                    .id("cloud-add-account")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let name = this.cloud_name.read(cx).value().to_string();
                        let selector = this.cloud_selector.read(cx).value().to_string();
                        let scope = this.cloud_scope.read(cx).value().to_string();
                        let sec = this.cloud_secondary.read(cx).value().to_string();
                        let opt = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
                        let acc = CloudAccount {
                            id: Uuid::new_v4(),
                            provider: sel,
                            display_name: if name.trim().is_empty() {
                                format!("{} account", sel.display_name())
                            } else {
                                name.trim().to_string()
                            },
                            profile_selector: selector.trim().to_string(),
                            scope_id: opt(&scope),
                            secondary_scope: opt(&sec),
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
                                cx.default_global::<ConnectionsUi>().link_open = false;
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
            )
    }

    pub(super) fn account_state(&self, ui: &ConnectionsUi, acc: &CloudAccount) -> AccountState {
        if ui.verifying.contains(&acc.id) {
            return AccountState::Verifying;
        }
        if ui.expired.contains_key(&acc.id) {
            return AccountState::Expired;
        }
        match self.vm.cloud.verified_identities.get(&acc.id) {
            Some(info) if info.expires_at.is_some_and(|at| at <= Utc::now()) => {
                AccountState::Expired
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
        let expired = matches!(state, AccountState::Expired);
        let info = match &state {
            AccountState::Verified(info) => Some(info.clone()),
            _ => None,
        };

        let pill = match &state {
            AccountState::Verifying => tint_pill(
                "\u{25cc} Verifying\u{2026}",
                t.info_bg,
                t.info,
                type_scale::SMALL,
                22.0,
                9.0,
            ),
            AccountState::Expired => icon_pill(
                IconName::TriangleAlert,
                "Session expired",
                t.warning_bg,
                t.warning,
                type_scale::SMALL,
                22.0,
                9.0,
            ),
            AccountState::Verified(_) => tint_pill(
                "\u{2713} Verified",
                t.success_bg,
                t.success,
                type_scale::SMALL,
                22.0,
                9.0,
            ),
            AccountState::Unverified => tint_pill(
                "\u{25cb} Not verified",
                t.surface_raised,
                t.text_secondary,
                type_scale::SMALL,
                22.0,
                9.0,
            ),
        };
        let method = info
            .as_ref()
            .map(auth_source_label)
            .unwrap_or_else(|| cli_name(acc.provider).to_string());
        let (principal, principal_fg) = match (&info, &state) {
            (Some(i), _) => (short_principal(&i.principal), t.text_primary),
            (None, AccountState::Verifying) => {
                ("Asking the CLI\u{2026}".to_string(), t.text_secondary)
            }
            (None, _) => ("Not checked yet".to_string(), t.text_muted),
        };
        let mut place = Vec::new();
        if let Some(region) = acc.secondary_scope.as_deref().filter(|r| !r.is_empty()) {
            place.push(format!("Region {region}"));
        }
        if info.as_ref().is_some_and(|i| {
            i.provider == CloudProvider::Gcp && i.auth_source.contains("gcloud CLI only")
        }) {
            place.push("not Application Default Credentials".to_string());
        }

        let acc_verify = acc.clone();
        let acc_discover = acc.clone();
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.0))
            .px(px(14.0))
            .py(px(12.0))
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(36.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.surface_raised)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(type_scale::SMALL))
                    .font_weight(FontWeight::BOLD)
                    .text_color(t.text_primary)
                    .child(provider_monogram(acc.provider)),
            )
            .child(
                div()
                    .w(px(150.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(type_scale::BODY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child(acc.display_name.clone()),
                    )
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::CODE))
                            .line_height(px(18.0))
                            .text_color(t.text_secondary)
                            .child(account_handle(acc)),
                    ),
            )
            .child(
                tint_pill(method, t.surface_raised, t.text_secondary, 11.5, 22.0, 9.0)
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(200.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::CODE))
                            .line_height(px(18.0))
                            .text_color(principal_fg)
                            .child(principal),
                    )
                    .when(!place.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(type_scale::SMALL))
                                .line_height(px(16.0))
                                .text_color(t.text_muted)
                                .child(place.join(" \u{00b7} ")),
                        )
                    }),
            )
            .child(pill)
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .gap(px(4.0))
                    .child(
                        page_button(
                            t,
                            ButtonTone::Secondary,
                            None,
                            "Verify",
                            sizes::ELEMENT_SM,
                            verifying,
                        )
                        .id(SharedString::from(format!("cverify-{acc_id}")))
                        .when(!verifying, |el| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                this.verify_cloud_account(acc_verify.clone(), cx);
                            }))
                        }),
                    )
                    .child(
                        page_button(
                            t,
                            ButtonTone::Ghost,
                            None,
                            "Discover",
                            sizes::ELEMENT_SM,
                            expired || self.vm.cloud.loading,
                        )
                        .id(SharedString::from(format!("cdisc-{acc_id}")))
                        .when(!expired, |el| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                let ui = cx.default_global::<ConnectionsUi>();
                                ui.picker_account = Some(acc_discover.id);
                                this.discover_cloud_account(acc_discover.clone(), cx);
                                this.open_cloud_picker(cx);
                            }))
                        }),
                    )
                    .child(
                        page_button(
                            t,
                            ButtonTone::Ghost,
                            None,
                            "Unlink",
                            sizes::ELEMENT_SM,
                            false,
                        )
                        .text_color(t.text_secondary)
                        .id(SharedString::from(format!("cunlink-{acc_id}")))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.default_global::<ConnectionsUi>().confirm_unlink = Some(acc_id);
                            cx.notify();
                        })),
                    ),
            );

        let mut wrap = div()
            .flex()
            .flex_col()
            .when(!first, |el| el.border_t_1().border_color(t.border_subtle))
            .child(row);
        if expired {
            wrap = wrap.child(self.render_expired_notice(t, acc, cx));
        }

        if ui.confirm_unlink == Some(acc_id) {
            let users = self
                .vm
                .profiles
                .iter()
                .filter(|p| p.cloud_account_id == Some(acc_id))
                .count();
            wrap = wrap.child(
                div()
                    .mt(px(0.0))
                    .mr(px(14.0))
                    .mb(px(12.0))
                    .ml(px(62.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.warning_bg)
                    .child(
                        div()
                            .text_size(px(type_scale::BODY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.warning)
                            .child(format!("Unlink {}?", acc.display_name)),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::CODE))
                            .line_height(px(18.0))
                            .text_color(t.text_primary)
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
                                page_button(t, ButtonTone::Secondary, None, "Cancel", sizes::ELEMENT_MD, false)
                                    .id(SharedString::from(format!("cunlink-cancel-{acc_id}")))
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.default_global::<ConnectionsUi>().confirm_unlink = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                page_button(
                                    t,
                                    ButtonTone::Primary,
                                    None,
                                    "Unlink account",
                                    sizes::ELEMENT_MD,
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
        wrap
    }

    /// Expired sign-in under an account row: what ended, what is paused, and the exact
    /// command to run in Terminal (copied, never run by the app).
    fn render_expired_notice(
        &self,
        t: &AstryxTokens,
        acc: &CloudAccount,
        cx: &mut Context<Self>,
    ) -> Div {
        let command = sign_in_command(acc);
        let copy_command = command.clone();
        let hover = t.surface_hover;
        div()
            .mr(px(14.0))
            .mb(px(12.0))
            .ml(px(62.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(14.0))
            .px(px(14.0))
            .py(px(12.0))
            .rounded(px(radii::CONTAINER))
            .bg(t.warning_bg)
            .child(
                div()
                    .flex_1()
                    .min_w(px(260.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(type_scale::BODY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.warning)
                            .child("Session expired"),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::CODE))
                            .line_height(px(18.0))
                            .text_color(t.text_primary)
                            .child(format!(
                                "{} has ended. Verify and Discover are paused until you sign in again. Run this in Terminal, then choose Verify:",
                                expired_subject(acc)
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .h(px(30.0))
                            .pl(px(10.0))
                            .pr(px(4.0))
                            .rounded(px(radii::ELEMENT))
                            .bg(t.surface)
                            .self_start()
                            .child(
                                div()
                                    .font_family(type_scale::MONO_FAMILY)
                                    .text_size(px(type_scale::CODE))
                                    .text_color(t.text_primary)
                                    .whitespace_nowrap()
                                    .child(command),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("cexp-copy-{}", acc.id)))
                                    .size(px(24.0))
                                    .rounded(px(radii::INNER))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover))
                                    .child(lucide(IconName::Copy, 13.0, t.text_secondary))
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
                    ),
            )
            .child(
                page_button(
                    t,
                    ButtonTone::Primary,
                    None,
                    "Sign in again",
                    sizes::ELEMENT_MD,
                    true,
                )
                .id(SharedString::from(format!("cexp-signin-{}", acc.id))),
            )
    }
}

/// Two-letter monogram from a profile name: `orders-db` -> `OD`.
fn profile_monogram(name: &str) -> String {
    let mut parts = name
        .split(|c: char| c == '-' || c == '_' || c == ' ' || c == '.')
        .filter(|s| !s.is_empty());
    let first = parts.next().and_then(|s| s.chars().next());
    let second = parts
        .next()
        .and_then(|s| s.chars().next())
        .or_else(|| name.chars().nth(1));
    first
        .into_iter()
        .chain(second)
        .collect::<String>()
        .to_uppercase()
}

/// Where a profile points: `host:port/database`, or the file path with `~` for home.
fn profile_target(p: &ConnectionProfile) -> String {
    if p.engine.is_file_based() {
        let path = p
            .sqlite_path
            .as_ref()
            .map(|s| s.display().to_string())
            .unwrap_or_default();
        return match std::env::var("HOME") {
            Ok(home) if !home.is_empty() && path.starts_with(&home) => {
                format!("~{}", &path[home.len()..])
            }
            _ => path,
        };
    }
    let host = if p.host.contains(':') {
        format!("[{}]", p.host)
    } else {
        p.host.clone()
    };
    if p.database.is_empty() {
        format!("{host}:{}", p.port)
    } else {
        format!("{host}:{}/{}", p.port, p.database)
    }
}

/// Route line under the target: `SSH tunnel via bastion`, `Cloud SQL Auth Proxy`,
/// `Direct · TLS verify full`, or `Local file on this Mac`.
fn route_line(p: &ConnectionProfile) -> String {
    if p.engine.is_file_based() {
        return "Local file on this Mac".to_string();
    }
    match p.transport.hops.first() {
        None | Some(TransportHop::Direct) => {
            format!("Direct \u{00b7} {}", tls_short(p.tls_policy.mode))
        }
        Some(TransportHop::Ssh { host, .. }) => format!("SSH tunnel via {host}"),
        Some(h) => hop_name(h).to_string(),
    }
}

fn route_icon(p: &ConnectionProfile) -> IconName {
    if p.engine.is_file_based() {
        IconName::HardDrive
    } else if p.transport.hops.is_empty() {
        IconName::Lock
    } else {
        IconName::Route
    }
}

/// The CLI an account signs in through.
fn cli_name(p: CloudProvider) -> &'static str {
    match p {
        CloudProvider::Aws => "aws CLI",
        CloudProvider::Gcp => "gcloud CLI",
        CloudProvider::Azure => "az CLI",
    }
}

/// The account's handle under its name: the AWS profile, GCP project, or Azure subscription.
fn account_handle(acc: &CloudAccount) -> String {
    let pick = |v: Option<&String>| v.filter(|s| !s.is_empty()).cloned();
    match acc.provider {
        CloudProvider::Aws => Some(acc.profile_selector.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "default".to_string()),
        CloudProvider::Gcp | CloudProvider::Azure => pick(acc.scope_id.as_ref())
            .or_else(|| Some(acc.profile_selector.clone()).filter(|s| !s.is_empty()))
            .unwrap_or_default(),
    }
}

/// Shortens an AWS assumed-role ARN to `assumed-role/Role`; other principals are unchanged.
fn short_principal(principal: &str) -> String {
    if let Some(at) = principal.find("assumed-role/") {
        let rest = &principal[at..];
        let mut parts = rest.splitn(3, '/');
        if let (Some(a), Some(role)) = (parts.next(), parts.next()) {
            return format!("{a}/{role}");
        }
    }
    principal.to_string()
}

/// Tinted pill with a leading icon, e.g. a lock before "Read-only".
fn icon_pill(
    icon: IconName,
    label: &'static str,
    bg: gpui_kit::Hsla,
    fg: gpui_kit::Hsla,
    size: f32,
    line: f32,
    pad: f32,
) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(4.0))
        .h(px(line))
        .px(px(pad))
        .rounded_full()
        .bg(bg)
        .text_size(px(size))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .whitespace_nowrap()
        .child(lucide(icon, size - 1.0, fg))
        .child(label)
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
        engine_from_hint, profile_monogram, profile_target, route_line, short_principal,
        sign_in_command,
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
        assert_eq!(route_line(&p), "Direct · TLS verify full");
        assert_eq!(profile_target(&p), "db.example.com:5432/billing");
    }

    #[test]
    fn monograms_and_principals_read_short() {
        assert_eq!(profile_monogram("orders-db"), "OD");
        assert_eq!(profile_monogram("analytics"), "AN");
        assert_eq!(
            short_principal("arn:aws:sts::000000000000:assumed-role/ReadOnly/analyst"),
            "assumed-role/ReadOnly"
        );
        assert_eq!(
            short_principal("analyst@example.com"),
            "analyst@example.com"
        );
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
