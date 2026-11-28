//! Connection dialog: a four-step wizard (general, connectivity, authentication, advanced and
//! safety) with connection-string paste, inline validation, a route preview, and a footer
//! for checking, saving, or saving and connecting.

use super::diagnostics::DiagnosticsOrigin;
use super::settings::{
    PageInput, checkbox, field, icon_label_button, page_input, page_input_value, rows_card,
    select_pill, setting_row, toggle_switch,
};
use super::*;
use ds_design_system::{ButtonSize, ButtonTone, sizes, soft_button, type_scale};
use ds_domain::{HelperStatus, TransportHop};
use gpui_kit::{App, Div, Global};

const PASTE_KEY: &str = "wizard-paste";

/// Dialog-local state: connection-string feedback and the inline validation error.
#[derive(Default, Clone)]
struct WizardUi {
    /// `(succeeded, message)` for the last connection-string fill.
    paste_feedback: Option<(bool, String)>,
    /// Validation or save error shown at the top of the dialog.
    error: Option<(String, Option<String>)>,
}

impl Global for WizardUi {}

// -----------------------------------------------------------------------------
// Connection string parsing
// -----------------------------------------------------------------------------

/// Fields recovered from a connection URL. Optional fields are left untouched in the draft
/// when absent.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedConnection {
    engine: EngineKind,
    host: String,
    port: u16,
    database: Option<String>,
    username: Option<String>,
    password: Option<String>,
    sqlite_path: Option<String>,
}

/// Decodes `%XX` escapes. Rejects truncated or non-hex escapes and invalid UTF-8.
fn percent_decode(s: &str) -> Result<String, String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let pair = bytes
                .get(i + 1..i + 3)
                .filter(|p| p.iter().all(u8::is_ascii_hexdigit))
                .ok_or_else(|| "The connection string has an invalid % escape.".to_string())?;
            let hex = std::str::from_utf8(pair).map_err(|e| e.to_string())?;
            out.push(u8::from_str_radix(hex, 16).map_err(|e| e.to_string())?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out)
        .map_err(|_| "A %-encoded part of the connection string is not valid UTF-8.".to_string())
}

fn non_empty(s: String) -> Option<String> {
    if s.is_empty() { None } else { Some(s) }
}

/// Parses `postgres://`, `postgresql://`, `mysql://`, `mariadb://`, and `sqlite:///path`
/// URLs. Error messages never repeat the user name or password.
fn parse_connection_string(input: &str) -> Result<ParsedConnection, String> {
    let s = input.trim();
    if s.is_empty() {
        return Err("Paste a connection string first.".to_string());
    }
    let (scheme, rest) = s.split_once(':').ok_or_else(|| {
        "That does not look like a connection URL. Start with postgres://, mysql://, or sqlite:///."
            .to_string()
    })?;
    let engine = match scheme.to_ascii_lowercase().as_str() {
        "postgres" | "postgresql" => EngineKind::Postgres,
        "mysql" => EngineKind::Mysql,
        "mariadb" => EngineKind::MariaDb,
        "sqlite" | "sqlite3" => EngineKind::Sqlite,
        _ => {
            return Err(
                "Unsupported scheme. Use postgres://, postgresql://, mysql://, or sqlite:///path."
                    .to_string(),
            );
        }
    };

    if engine.is_file_based() {
        let path = rest.strip_prefix("//").unwrap_or(rest);
        let path = path.split(['?', '#']).next().unwrap_or_default();
        let path = percent_decode(path)?;
        if path.is_empty() {
            return Err("The SQLite URL has no file path, as in sqlite:///path/to/file.db.".into());
        }
        return Ok(ParsedConnection {
            engine,
            host: String::new(),
            port: 0,
            database: None,
            username: None,
            password: None,
            sqlite_path: Some(path),
        });
    }

    let rest = rest.strip_prefix("//").ok_or_else(|| {
        "Expected // after the scheme, as in postgres://host:5432/database.".to_string()
    })?;
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (userinfo, hostport) = match authority.rfind('@') {
        Some(i) => (Some(&authority[..i]), &authority[i + 1..]),
        None => (None, authority),
    };

    let (username, password) = match userinfo {
        Some(info) => {
            let (u, p) = match info.split_once(':') {
                Some((u, p)) => (u, Some(p)),
                None => (info, None),
            };
            let password = match p {
                Some(p) => non_empty(percent_decode(p)?),
                None => None,
            };
            (non_empty(percent_decode(u)?), password)
        }
        None => (None, None),
    };

    let (host, port_text) = if let Some(after) = hostport.strip_prefix('[') {
        let end = after
            .find(']')
            .ok_or_else(|| "The IPv6 address is missing its closing ].".to_string())?;
        let tail = &after[end + 1..];
        let port = if tail.is_empty() {
            None
        } else {
            Some(
                tail.strip_prefix(':')
                    .ok_or_else(|| "Unexpected text after the IPv6 address.".to_string())?,
            )
        };
        (after[..end].to_string(), port)
    } else {
        if hostport.matches(':').count() > 1 {
            return Err(
                "Wrap IPv6 addresses in square brackets, as in postgres://[::1]:5432/database."
                    .to_string(),
            );
        }
        match hostport.split_once(':') {
            Some((h, p)) => (percent_decode(h)?, Some(p)),
            None => (percent_decode(hostport)?, None),
        }
    };
    if host.is_empty() {
        return Err("The connection string has no host.".to_string());
    }
    if host.contains(',') {
        return Err("Connection strings with several hosts are not supported.".to_string());
    }

    let port = match port_text {
        None | Some("") => engine.default_port().unwrap_or(0),
        Some(p) => p
            .parse::<u16>()
            .ok()
            .filter(|n| *n != 0)
            .ok_or_else(|| "The port must be a number from 1 to 65535.".to_string())?,
    };
    let database = non_empty(percent_decode(path.trim_end_matches('/'))?);

    Ok(ParsedConnection {
        engine,
        host,
        port,
        database,
        username,
        password,
        sqlite_path: None,
    })
}

// -----------------------------------------------------------------------------
// Draft prefill from a saved profile
// -----------------------------------------------------------------------------

/// Builds a wizard draft that edits `p`. Passwords are never read back; the draft's
/// password stays empty.
fn draft_from_profile(p: &ConnectionProfile) -> ConnectionWizardDraft {
    let mut d = ConnectionWizardDraft {
        editing_id: Some(p.id),
        engine: p.engine,
        environment: p.environment,
        auth_method: p.auth_method,
        tls_mode: if p.tls_policy.mode == TlsMode::LoopbackProxy {
            TlsMode::VerifyFull
        } else {
            p.tls_policy.mode
        },
        readonly: p.readonly,
        remember_secret: p.remember_secret,
        history_save_sql: p.history_save_sql,
        cloud_account_id: p.cloud_account_id,
        name: p.name.clone(),
        folder: p.folder.clone().unwrap_or_default(),
        host: p.host.clone(),
        port: if p.port == 0 {
            String::new()
        } else {
            p.port.to_string()
        },
        database: p.database.clone(),
        username: p.username.clone(),
        sqlite_path: p
            .sqlite_path
            .as_ref()
            .map(|s| s.display().to_string())
            .unwrap_or_default(),
        custom_ca_path: p
            .tls_policy
            .custom_ca_path
            .as_ref()
            .map(|s| s.display().to_string())
            .unwrap_or_default(),
        ..ConnectionWizardDraft::default()
    };
    if let Some(r) = &p.aws_region {
        d.aws_region = r.clone();
    }

    let key_path = |f: &Option<std::path::PathBuf>| {
        f.as_ref()
            .map(|k| k.display().to_string())
            .unwrap_or_default()
    };
    match p.transport.hops.as_slice() {
        [
            TransportHop::Ssh {
                host,
                port,
                username,
                identity_file,
                ..
            },
        ] => {
            d.transport_kind = TransportKindChoice::Ssh;
            d.ssh_host = host.clone();
            d.ssh_port = port.to_string();
            d.ssh_user = username.clone();
            d.ssh_key_path = key_path(identity_file);
        }
        [
            TransportHop::Socks5 {
                proxy_host,
                proxy_port,
                ..
            },
        ] => {
            d.transport_kind = TransportKindChoice::Socks5;
            d.socks_host = proxy_host.clone();
            d.socks_port = proxy_port.to_string();
        }
        [
            TransportHop::KubernetesPortForward {
                namespace, target, ..
            },
        ] => {
            d.transport_kind = TransportKindChoice::Kubernetes;
            d.kube_namespace = namespace.clone();
            d.kube_target = target.clone();
        }
        [
            TransportHop::AwsSsm {
                aws_profile,
                region,
                target_instance_id,
                ..
            },
        ] => {
            d.transport_kind = TransportKindChoice::AwsSsm;
            d.aws_profile = aws_profile.clone().unwrap_or_default();
            d.aws_region = region.clone();
            d.aws_ssm_target = target_instance_id.clone();
        }
        [
            TransportHop::GcpCloudSqlProxy {
                instance_connection_name,
                private_ip,
                ..
            },
        ] => {
            d.transport_kind = TransportKindChoice::GcpCloudSql;
            d.gcp_connection_name = instance_connection_name.clone();
            d.gcp_private_ip = *private_ip;
        }
        [
            TransportHop::GcpIapTunnel {
                project,
                zone,
                instance_name,
                ..
            },
            TransportHop::Ssh {
                username,
                identity_file,
                ..
            },
        ] => {
            d.transport_kind = TransportKindChoice::GcpIapSsh;
            d.gcp_project = project.clone();
            d.gcp_zone = zone.clone();
            d.gcp_vm_name = instance_name.clone();
            d.ssh_user = username.clone();
            d.ssh_key_path = key_path(identity_file);
        }
        [
            TransportHop::AzureBastion {
                resource_group,
                bastion_name,
                target_resource_id,
                ..
            },
            TransportHop::Ssh {
                username,
                identity_file,
                ..
            },
        ] => {
            d.transport_kind = TransportKindChoice::AzureBastionSsh;
            d.azure_rg = resource_group.clone();
            d.azure_bastion = bastion_name.clone();
            d.azure_vm_id = target_resource_id.clone();
            d.ssh_user = username.clone();
            d.ssh_key_path = key_path(identity_file);
        }
        _ => d.transport_kind = TransportKindChoice::Direct,
    }
    d
}

/// Value of the single tunnel-target input for the draft's transport.
fn transport_target(d: &ConnectionWizardDraft) -> String {
    match d.transport_kind {
        TransportKindChoice::Direct => String::new(),
        TransportKindChoice::Ssh => d.ssh_host.clone(),
        TransportKindChoice::Socks5 => d.socks_host.clone(),
        TransportKindChoice::Kubernetes => d.kube_target.clone(),
        TransportKindChoice::AwsSsm => d.aws_ssm_target.clone(),
        TransportKindChoice::GcpCloudSql => d.gcp_connection_name.clone(),
        TransportKindChoice::GcpIapSsh => d.gcp_vm_name.clone(),
        TransportKindChoice::AzureBastionSsh => d.azure_bastion.clone(),
    }
}

// -----------------------------------------------------------------------------
// Labels and route preview
// -----------------------------------------------------------------------------

fn env_name(env: Environment) -> &'static str {
    match env {
        Environment::Local => "Local",
        Environment::Dev => "Development",
        Environment::Staging => "Staging",
        Environment::Production => "Production",
    }
}

fn transport_name(kind: TransportKindChoice) -> &'static str {
    match kind {
        TransportKindChoice::Direct => "Direct",
        TransportKindChoice::Ssh => "SSH tunnel",
        TransportKindChoice::Socks5 => "SOCKS5 proxy",
        TransportKindChoice::Kubernetes => "Kubernetes port-forward",
        TransportKindChoice::AwsSsm => "AWS SSM",
        TransportKindChoice::GcpCloudSql => "Cloud SQL Auth Proxy",
        TransportKindChoice::GcpIapSsh => "GCP IAP + SSH",
        TransportKindChoice::AzureBastionSsh => "Azure Bastion + SSH",
    }
}

fn auth_name(m: AuthMethod) -> &'static str {
    match m {
        AuthMethod::None => "None",
        AuthMethod::Password => "Password",
        AuthMethod::AwsRdsIam => "AWS RDS IAM",
        AuthMethod::GcpCloudSqlIam => "Cloud SQL IAM",
        AuthMethod::AzureEntra => "Microsoft Entra ID",
    }
}

fn tls_name(m: TlsMode) -> &'static str {
    match m {
        TlsMode::VerifyFull => "Verify full",
        TlsMode::VerifyCa => "Verify CA only",
        TlsMode::Require => "Require, no host check",
        TlsMode::Disable => "Off",
        TlsMode::LoopbackProxy => "Proxy loopback",
    }
}

/// Plain-words description of what the TLS setting verifies for `host`.
fn tls_explainer(mode: TlsMode, host: &str) -> String {
    match mode {
        TlsMode::VerifyFull => {
            format!("TLS checks the certificate chain and the host name {host}.")
        }
        TlsMode::VerifyCa => "TLS checks the certificate chain but not the host name.".into(),
        TlsMode::Require => "Encrypted, but the server's identity is not verified.".into(),
        TlsMode::Disable => "Not encrypted. Use only for local development.".into(),
        TlsMode::LoopbackProxy => {
            "The Cloud SQL Auth Proxy encrypts traffic; only the local loopback leg is plain."
                .into()
        }
    }
}

/// Label and hint for the tunnel-target input, or `None` for a direct route.
fn target_field(kind: TransportKindChoice) -> Option<(&'static str, &'static str)> {
    match kind {
        TransportKindChoice::Direct => None,
        TransportKindChoice::Ssh => Some((
            "SSH host",
            "Bastion host name or IP address. Your SSH agent provides the key.",
        )),
        TransportKindChoice::Socks5 => Some((
            "Proxy host",
            "SOCKS5 proxy host. Database host names are resolved by the proxy.",
        )),
        TransportKindChoice::Kubernetes => Some((
            "Service or pod",
            "For example svc/postgres or pod/db-0. Uses your current kubectl context.",
        )),
        TransportKindChoice::AwsSsm => Some((
            "Instance ID",
            "The EC2 instance or managed node that can reach the database.",
        )),
        TransportKindChoice::GcpCloudSql => Some((
            "Instance connection name",
            "In the form project:region:instance.",
        )),
        TransportKindChoice::GcpIapSsh => Some((
            "VM name",
            "The Compute Engine VM reached through IAP, then SSH.",
        )),
        TransportKindChoice::AzureBastionSsh => Some((
            "Bastion name",
            "The Azure Bastion host reached first, then SSH.",
        )),
    }
}

/// Official helper binaries a route and sign-in method need (matches the diagnostics stage).
fn helpers_needed(kind: TransportKindChoice, auth: AuthMethod) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = match kind {
        TransportKindChoice::Direct | TransportKindChoice::Socks5 => vec![],
        TransportKindChoice::Ssh => vec!["ssh"],
        TransportKindChoice::Kubernetes => vec!["kubectl"],
        TransportKindChoice::AwsSsm => vec!["aws", "session-manager-plugin"],
        TransportKindChoice::GcpCloudSql => vec!["cloud-sql-proxy"],
        TransportKindChoice::GcpIapSsh => vec!["gcloud", "ssh"],
        TransportKindChoice::AzureBastionSsh => vec!["az", "ssh"],
    };
    match auth {
        AuthMethod::AwsRdsIam => out.push("aws"),
        AuthMethod::GcpCloudSqlIam => out.push("gcloud"),
        AuthMethod::AzureEntra => out.push("az"),
        AuthMethod::None | AuthMethod::Password => {}
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Nodes of the route preview, from this Mac to the database.
fn route_nodes(kind: TransportKindChoice, target: &str, host: &str, port: &str) -> Vec<String> {
    let or = |v: &str, fallback: &str| {
        if v.trim().is_empty() {
            fallback.to_string()
        } else {
            v.trim().to_string()
        }
    };
    let dest = format!("{}:{}", or(host, "database host"), or(port, "port"));
    let local = "Local 127.0.0.1".to_string();
    match kind {
        TransportKindChoice::Direct => vec!["This Mac".into(), dest],
        TransportKindChoice::Ssh => vec![local, format!("SSH {}", or(target, "host")), dest],
        TransportKindChoice::Socks5 => vec![
            "This Mac".into(),
            format!("SOCKS5 {}", or(target, "proxy")),
            dest,
        ],
        TransportKindChoice::Kubernetes => vec![
            local,
            format!("kubectl port-forward {}", or(target, "target")),
            dest,
        ],
        TransportKindChoice::AwsSsm => {
            vec![local, format!("AWS SSM {}", or(target, "instance")), dest]
        }
        TransportKindChoice::GcpCloudSql => vec![
            local,
            "Cloud SQL Auth Proxy".into(),
            format!("Instance {}", or(target, "connection name")),
        ],
        TransportKindChoice::GcpIapSsh => vec![
            local,
            format!("IAP {}", or(target, "VM")),
            "SSH".into(),
            dest,
        ],
        TransportKindChoice::AzureBastionSsh => vec![
            local,
            format!("Bastion {}", or(target, "host")),
            "SSH".into(),
            dest,
        ],
    }
}

fn set_input(input: &Entity<InputState>, value: String, window: &mut Window, cx: &mut App) {
    input.update(cx, |i, cx| i.set_value(value, window, cx));
}

fn paste_on_enter(this: &mut StudioShell, window: &mut Window, cx: &mut Context<StudioShell>) {
    this.wizard_apply_connection_string(window, cx);
}

impl StudioShell {
    // -------------------------------------------------------------------------
    // Opening and filling the dialog
    // -------------------------------------------------------------------------

    /// Opens the connection dialog on `draft`, filling every input from it.
    pub(super) fn open_wizard_with_draft(
        &mut self,
        draft: ConnectionWizardDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vm.wizard = draft;
        let d = self.vm.wizard.clone();
        set_input(&self.wiz_name, d.name.clone(), window, cx);
        set_input(&self.wiz_host, d.host.clone(), window, cx);
        set_input(&self.wiz_port, d.port.clone(), window, cx);
        set_input(&self.wiz_db, d.database.clone(), window, cx);
        set_input(&self.wiz_user, d.username.clone(), window, cx);
        set_input(&self.wiz_pass, String::new(), window, cx);
        set_input(&self.wiz_sqlite, d.sqlite_path.clone(), window, cx);
        set_input(&self.wiz_transport_target, transport_target(&d), window, cx);
        if let Some(paste) = page_input(cx, PASTE_KEY) {
            set_input(&paste, String::new(), window, cx);
        }
        cx.set_global(WizardUi::default());
        self.vm.modal = Some(ModalKind::ConnectionWizard);
        self.vm.show_command_palette = false;
        cx.notify();
    }

    /// Opens the connection dialog to edit a saved profile.
    pub(super) fn open_wizard_for_profile(
        &mut self,
        profile: &ConnectionProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut draft = draft_from_profile(profile);
        if self.vm.settings.strict_prod_readonly && draft.environment.is_production() {
            draft.readonly = true;
        }
        self.open_wizard_with_draft(draft, window, cx);
    }

    fn wizard_apply_connection_string(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = page_input_value(cx, PASTE_KEY);
        let feedback = match parse_connection_string(&raw) {
            Ok(p) => {
                self.vm.wizard.engine = p.engine;
                if let Some(path) = &p.sqlite_path {
                    set_input(&self.wiz_sqlite, path.clone(), window, cx);
                } else {
                    set_input(&self.wiz_host, p.host.clone(), window, cx);
                    set_input(&self.wiz_port, p.port.to_string(), window, cx);
                    if let Some(db) = &p.database {
                        set_input(&self.wiz_db, db.clone(), window, cx);
                    }
                    if let Some(user) = &p.username {
                        set_input(&self.wiz_user, user.clone(), window, cx);
                    }
                }
                let had_password = p.password.is_some();
                if let Some(pw) = p.password {
                    set_input(&self.wiz_pass, pw, window, cx);
                    // A pasted password is never remembered silently.
                    self.vm.wizard.remember_secret = false;
                    if self.vm.wizard.auth_method == AuthMethod::None {
                        self.vm.wizard.auth_method = AuthMethod::Password;
                    }
                }
                if let Some(paste) = page_input(cx, PASTE_KEY) {
                    set_input(&paste, String::new(), window, cx);
                }
                let mut msg = format!("Filled in a {} connection.", p.engine.display_name());
                if had_password {
                    msg.push_str(
                        " The password went into the password field only and will not be remembered unless you turn that on.",
                    );
                }
                (true, msg)
            }
            Err(e) => (false, e),
        };
        cx.default_global::<WizardUi>().paste_feedback = Some(feedback);
        cx.notify();
    }

    // -------------------------------------------------------------------------
    // Saving and checking
    // -------------------------------------------------------------------------

    /// When editing without retyping the password, the existing Keychain reference to keep.
    fn wizard_kept_secret_ref(&self) -> Option<String> {
        let id = self.vm.wizard.editing_id?;
        if !self.vm.wizard.password.is_empty() || self.vm.wizard.auth_method != AuthMethod::Password
        {
            return None;
        }
        self.vm
            .profiles
            .iter()
            .find(|p| p.id == id)?
            .auth_secret_ref
            .clone()
    }

    /// Moves a save error raised while the dialog is open into the dialog itself.
    fn wizard_capture_save_error(&mut self, cx: &mut Context<Self>) {
        if self.vm.modal == Some(ModalKind::ConnectionWizard)
            && let Some(err) = self.vm.banner_error.take()
        {
            cx.default_global::<WizardUi>().error = Some(err);
        }
        cx.notify();
    }

    fn wizard_save(&mut self, connect_after: bool, cx: &mut Context<Self>) {
        self.sync_wizard_from_inputs(cx);
        if self.vm.settings.strict_prod_readonly && self.vm.wizard.environment.is_production() {
            self.vm.wizard.readonly = true;
        }
        let candidate = self.vm.wizard.to_profile();
        if let Err(e) = candidate.validate() {
            cx.default_global::<WizardUi>().error = Some((e.message, e.remediation));
            cx.notify();
            return;
        }
        cx.default_global::<WizardUi>().error = None;

        let Some(secret_ref) = self.wizard_kept_secret_ref() else {
            self.save_wizard_profile(connect_after, cx);
            self.wizard_capture_save_error(cx);
            return;
        };

        // Editing without a new password: save, then restore the existing Keychain reference
        // before connecting so the stored password keeps working.
        self.save_wizard_profile(false, cx);
        if self.vm.modal == Some(ModalKind::ConnectionWizard) {
            self.wizard_capture_save_error(cx);
            return;
        }
        if let Some(mut saved) = self
            .vm
            .profiles
            .iter()
            .find(|p| p.id == candidate.id)
            .cloned()
        {
            saved.auth_secret_ref = Some(secret_ref);
            if let Err(e) = self.services.repo.upsert_profile(&saved) {
                self.vm.banner_error = Some((e.message, e.remediation));
                cx.notify();
                return;
            }
            self.vm.profiles = self.services.repo.list_profiles().unwrap_or_default();
            if connect_after {
                self.connect_profile(saved, cx);
                return;
            }
        }
        cx.notify();
    }

    fn wizard_check_connection(&mut self, cx: &mut Context<Self>) {
        self.sync_wizard_from_inputs(cx);
        let mut prof = self.vm.wizard.to_profile();
        if let Some(secret_ref) = self.wizard_kept_secret_ref() {
            prof.auth_secret_ref = Some(secret_ref);
        }
        let sec = if self.vm.wizard.password.is_empty() {
            None
        } else {
            Some(SecretString::new(self.vm.wizard.password.clone()))
        };
        cx.set_global(DiagnosticsOrigin { from_wizard: true });
        self.run_diagnostics_for_profile(prof, sec, cx);
    }

    // -------------------------------------------------------------------------
    // Rendering
    // -------------------------------------------------------------------------

    pub(super) fn render_connection_wizard(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens;
        let ui = cx.try_global::<WizardUi>().cloned().unwrap_or_default();
        let tab = self.vm.wizard.tab;
        let env = self.vm.wizard.environment;

        let steps = div().flex().flex_wrap().gap(px(8.0)).children(
            [
                (WizardTab::General, 1, "General"),
                (WizardTab::Connectivity, 2, "Connectivity"),
                (WizardTab::Authentication, 3, "Authentication"),
                (WizardTab::Advanced, 4, "Advanced & safety"),
            ]
            .into_iter()
            .map(|(step, n, label)| {
                let active = tab == step;
                let hover = t.surface_hover;
                div()
                    .id(SharedString::from(format!("wiz-step-{n}")))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(sizes::ELEMENT_MD))
                    .pl(px(4.0))
                    .pr(px(14.0))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(if active { t.accent } else { t.surface_raised })
                    .when(!active, |el| el.hover(move |s| s.bg(hover)))
                    .child(
                        div()
                            .size(px(24.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(if active { t.on_accent } else { t.surface })
                            .text_size(px(type_scale::CAPTION))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if active { t.accent } else { t.text_secondary })
                            .child(n.to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::LABEL))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if active { t.on_accent } else { t.text_primary })
                            .child(label),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.wizard.tab = step;
                        cx.notify();
                    }))
            }),
        );

        let mut body = div().flex().flex_col().gap(px(20.0)).child(steps);

        if env.is_production() {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(env_badge(t, env))
                    .child(
                        div()
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_secondary)
                            .child(if self.vm.wizard.readonly {
                                "Production connection · read-only"
                            } else {
                                "Production connection · read-write"
                            }),
                    ),
            );
        }

        if let Some((msg, rem)) = ui.error.clone() {
            body = body.child(state_banner(
                t,
                SemanticTone::Danger,
                "Check the connection details",
                msg,
                rem,
            ));
        }

        body = body.child(match tab {
            WizardTab::General => self.render_wizard_general(t, &ui, cx),
            WizardTab::Connectivity => self.render_wizard_connectivity(t, cx),
            WizardTab::Authentication => self.render_wizard_auth(t, cx),
            WizardTab::Advanced => self.render_wizard_advanced(t, cx),
        });

        body.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .pt(px(16.0))
                .border_t_1()
                .border_color(t.border_subtle)
                .child(
                    icon_label_button(
                        t,
                        ButtonTone::Secondary,
                        ButtonSize::Medium,
                        IconName::Stethoscope,
                        "Check connection",
                        false,
                    )
                    .id("wiz-test")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.wizard_check_connection(cx);
                    })),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            soft_button(
                                t,
                                ButtonTone::Secondary,
                                ButtonSize::Medium,
                                "Save",
                                false,
                            )
                            .id("wiz-save")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.wizard_save(false, cx);
                            })),
                        )
                        .child(
                            soft_button(
                                t,
                                ButtonTone::Primary,
                                ButtonSize::Medium,
                                "Save & connect",
                                false,
                            )
                            .id("wiz-save-connect")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.wizard_save(true, cx);
                            })),
                        ),
                ),
        )
    }

    fn render_wizard_general(
        &self,
        t: &AstryxTokens,
        ui: &WizardUi,
        cx: &mut Context<Self>,
    ) -> Div {
        let w = &self.vm.wizard;
        let strict = self.vm.settings.strict_prod_readonly;

        let feedback = match &ui.paste_feedback {
            Some((ok, msg)) => div()
                .flex()
                .items_start()
                .gap(px(6.0))
                .text_size(px(type_scale::SMALL))
                .line_height(px(18.0))
                .text_color(if *ok { t.success } else { t.danger })
                .child(lucide(
                    if *ok {
                        IconName::CircleCheck
                    } else {
                        IconName::CircleAlert
                    },
                    14.0,
                    if *ok { t.success } else { t.danger },
                ))
                .child(msg.clone()),
            None => div()
                .text_size(px(type_scale::CAPTION))
                .line_height(px(16.0))
                .text_color(t.text_secondary)
                .child(
                    "Supports postgres://, postgresql://, mysql://, and sqlite:///path. A password in the string only fills the password field; it is not remembered unless you choose to.",
                ),
        };
        let paste = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .p(px(14.0))
            .rounded(px(radii::CONTAINER))
            .bg(t.sunken)
            .child(
                div()
                    .text_size(px(type_scale::LABEL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_primary)
                    .child("Paste a connection string"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().min_w_0().child(PageInput {
                        key: PASTE_KEY,
                        placeholder: "postgres://user@host:5432/database",
                        icon: Some((IconName::ClipboardPaste, t.text_secondary)),
                        shell: cx.weak_entity(),
                        on_enter: Some(paste_on_enter),
                        plain: false,
                    }))
                    .child(
                        soft_button(
                            t,
                            ButtonTone::Secondary,
                            ButtonSize::Medium,
                            "Fill in",
                            false,
                        )
                        .id("wiz-paste-apply")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.wizard_apply_connection_string(window, cx);
                        })),
                    ),
            )
            .child(feedback);

        let engines = div().flex().flex_wrap().gap(px(8.0)).children(
            [
                EngineKind::Postgres,
                EngineKind::Mysql,
                EngineKind::MariaDb,
                EngineKind::Sqlite,
            ]
            .into_iter()
            .map(|eng| {
                select_pill(t, eng.display_name(), w.engine == eng)
                    .id(SharedString::from(format!("eng-{eng:?}")))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.vm.wizard.engine = eng;
                        if let Some(p) = eng.default_port() {
                            this.wiz_port.update(cx, |i, cx| {
                                i.set_value(p.to_string(), window, cx);
                            });
                        }
                        cx.notify();
                    }))
            }),
        );

        let envs = div().flex().flex_wrap().gap(px(8.0)).children(
            [
                Environment::Local,
                Environment::Dev,
                Environment::Staging,
                Environment::Production,
            ]
            .into_iter()
            .map(|env| {
                select_pill(
                    t,
                    format!("{} {}", env_symbol(env), env_name(env)),
                    w.environment == env,
                )
                .id(SharedString::from(format!("env-{env:?}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.vm.wizard.environment = env;
                    if env.is_production() {
                        this.vm.wizard.readonly = true;
                        this.vm.wizard.history_save_sql = false;
                    }
                    cx.notify();
                }))
            }),
        );

        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(paste)
            .child(field(t, "Engine", None, engines))
            .child(field(t, "Environment", None, envs));

        if w.environment.is_production() {
            col = col.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.0))
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.prod_bg)
                    .border_1()
                    .border_color(t.prod_border)
                    .child(lucide(IconName::Lock, 15.0, t.prod_fg))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(type_scale::LABEL))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.prod_fg)
                                    .child("Production opens read-only automatically"),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::SMALL))
                                    .line_height(px(18.0))
                                    .text_color(t.prod_fg)
                                    .child(if strict {
                                        "Writes are blocked and SQL text is not saved in Activity. Read-only is locked by Settings › Privacy & safety."
                                    } else {
                                        "Writes are blocked and SQL text is not saved in Activity. You can change this under Advanced & safety."
                                    }),
                            ),
                    ),
            );
        }

        col = col.child(field(
            t,
            "Name",
            Some("Shown in the sidebar and in threads. Leave blank to use the engine and host."),
            Input::new(&self.wiz_name),
        ));

        if w.engine.is_file_based() {
            col.child(field(
                t,
                "Database file",
                Some("SQLite opens this file on your Mac directly; there is no network route or TLS."),
                Input::new(&self.wiz_sqlite),
            ))
        } else {
            col.child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(div().flex_1().min_w_0().child(field(
                        t,
                        "Host",
                        None,
                        Input::new(&self.wiz_host),
                    )))
                    .child(div().w(px(110.0)).child(field(
                        t,
                        "Port",
                        None,
                        Input::new(&self.wiz_port),
                    )))
                    .child(div().w(px(200.0)).child(field(
                        t,
                        "Database",
                        None,
                        Input::new(&self.wiz_db),
                    ))),
            )
        }
    }

    fn render_wizard_connectivity(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> Div {
        let w = &self.vm.wizard;
        if w.engine.is_file_based() {
            return div().child(state_banner(
                t,
                SemanticTone::Neutral,
                "Nothing to set up for SQLite",
                "SQLite opens a file on this Mac directly, so there is no network route or TLS.",
                None,
            ));
        }

        let kind = w.transport_kind;
        let transports = div().flex().flex_wrap().gap(px(8.0)).children(
            TransportKindChoice::ALL.iter().copied().map(|tk| {
                select_pill(t, transport_name(tk), kind == tk)
                    .id(SharedString::from(format!("tk-{tk:?}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.wizard.transport_kind = tk;
                        cx.notify();
                    }))
            }),
        );

        let host = self.wiz_host.read(cx).value().to_string();
        let port = self.wiz_port.read(cx).value().to_string();
        let target = self.wiz_transport_target.read(cx).value().to_string();

        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(field(t, "Route", None, transports));

        if let Some((label, hint)) = target_field(kind) {
            col = col.child(field(
                t,
                label,
                Some(hint),
                Input::new(&self.wiz_transport_target),
            ));
        }

        // Route preview.
        let nodes = route_nodes(kind, &target, &host, &port);
        let last = nodes.len().saturating_sub(1);
        let mut path = div().flex().flex_wrap().items_center().gap(px(6.0));
        for (i, node) in nodes.into_iter().enumerate() {
            path = path.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(24.0))
                    .px(px(10.0))
                    .rounded_full()
                    .bg(if i == last {
                        t.surface
                    } else {
                        t.surface_raised
                    })
                    .when(i == last, |el| el.border_1().border_color(t.border))
                    .font_family(type_scale::MONO_FAMILY)
                    .text_size(px(type_scale::CAPTION))
                    .text_color(t.text_primary)
                    .child(node),
            );
            if i != last {
                path = path.child(lucide(IconName::ArrowRight, 13.0, t.text_secondary));
            }
        }
        let effective_tls = if kind == TransportKindChoice::GcpCloudSql {
            TlsMode::LoopbackProxy
        } else {
            w.tls_mode
        };
        let tls_ok = matches!(
            effective_tls,
            TlsMode::VerifyFull | TlsMode::VerifyCa | TlsMode::LoopbackProxy
        );
        let host_for_tls = if host.trim().is_empty() {
            "of the database".to_string()
        } else {
            host.trim().to_string()
        };
        let mut tls_line = tls_explainer(effective_tls, &host_for_tls);
        if kind != TransportKindChoice::Direct
            && kind != TransportKindChoice::Socks5
            && effective_tls == TlsMode::VerifyFull
        {
            tls_line.push_str(" The tunnel's 127.0.0.1 address is never used for the check.");
        }
        col = col.child(
            card_surface(t)
                .gap(px(10.0))
                .child(section_header(t, "Route preview"))
                .child(path)
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(6.0))
                        .text_size(px(type_scale::SMALL))
                        .line_height(px(18.0))
                        .text_color(if tls_ok { t.text_secondary } else { t.warning })
                        .child(lucide(
                            if tls_ok {
                                IconName::ShieldCheck
                            } else {
                                IconName::TriangleAlert
                            },
                            14.0,
                            if tls_ok { t.success } else { t.warning },
                        ))
                        .child(format!("{}: {tls_line}", tls_name(effective_tls))),
                ),
        );

        // Helper tools.
        let needed = helpers_needed(kind, w.auth_method);
        if !needed.is_empty() {
            col = col.child(helper_notice(t, &needed, &self.vm.helpers));
        }
        col
    }

    fn render_wizard_auth(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> Div {
        let w = &self.vm.wizard;
        if w.engine.is_file_based() {
            return div().child(state_banner(
                t,
                SemanticTone::Neutral,
                "No sign-in for SQLite",
                "SQLite files are opened with your macOS user's file permissions.",
                None,
            ));
        }

        let methods = div().flex().flex_wrap().gap(px(8.0)).children(
            [
                AuthMethod::Password,
                AuthMethod::None,
                AuthMethod::AwsRdsIam,
                AuthMethod::GcpCloudSqlIam,
                AuthMethod::AzureEntra,
            ]
            .into_iter()
            .map(|am| {
                select_pill(t, auth_name(am), w.auth_method == am)
                    .id(SharedString::from(format!("am-{am:?}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.wizard.auth_method = am;
                        cx.notify();
                    }))
            }),
        );

        let mut col =
            div()
                .flex()
                .flex_col()
                .gap(px(18.0))
                .child(field(t, "Sign-in method", None, methods));

        let user_field =
            div()
                .flex_1()
                .min_w_0()
                .child(field(t, "User name", None, Input::new(&self.wiz_user)));

        match w.auth_method {
            AuthMethod::None => {
                col = col.child(
                    div()
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_secondary)
                        .child("No user name or password is sent. Use this only for trusted local servers."),
                );
            }
            AuthMethod::Password => {
                let editing_hint = if w.editing_id.is_some() {
                    Some("Saved passwords are never shown. Leave blank to keep the current one.")
                } else {
                    None
                };
                col = col
                    .child(
                        div().flex().gap(px(12.0)).child(user_field).child(
                            div().flex_1().min_w_0().child(field(
                                t,
                                "Password",
                                editing_hint,
                                Input::new(&self.wiz_pass),
                            )),
                        ),
                    )
                    .child(
                        div()
                            .id("wiz-remember-toggle")
                            .flex()
                            .items_start()
                            .gap(px(10.0))
                            .p(px(12.0))
                            .rounded(px(radii::CONTAINER))
                            .border_1()
                            .border_color(t.border)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover))
                            .child(checkbox(t, w.remember_secret))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(type_scale::LABEL))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text_primary)
                                            .child("Remember password in the macOS Keychain"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(type_scale::SMALL))
                                            .line_height(px(18.0))
                                            .text_color(t.text_secondary)
                                            .child(if w.remember_secret {
                                                "On: the password is stored in the macOS Keychain, never in plain text, and reused next time."
                                            } else {
                                                "Off: the password is kept in memory for this session only and forgotten when you quit."
                                            }),
                                    ),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.wizard.remember_secret = !this.vm.wizard.remember_secret;
                                cx.notify();
                            })),
                    );
            }
            AuthMethod::AwsRdsIam | AuthMethod::GcpCloudSqlIam | AuthMethod::AzureEntra => {
                let cli = match w.auth_method {
                    AuthMethod::AwsRdsIam => "AWS CLI",
                    AuthMethod::GcpCloudSqlIam => "gcloud CLI",
                    _ => "Azure CLI",
                };
                col = col.child(div().flex().child(user_field)).child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.0))
                        .text_size(px(type_scale::SMALL))
                        .line_height(px(18.0))
                        .text_color(t.text_secondary)
                        .child(lucide(IconName::KeyRound, 14.0, t.text_secondary))
                        .child(format!(
                            "A short-lived token is requested from your {cli} sign-in each time you connect. No password or token is stored."
                        )),
                );
            }
        }
        col
    }

    fn render_wizard_advanced(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> Div {
        let w = &self.vm.wizard;
        let locked = self.vm.settings.strict_prod_readonly && w.environment.is_production();
        let mut col = div().flex().flex_col().gap(px(18.0));

        if !w.engine.is_file_based() {
            let modes = div().flex().flex_wrap().gap(px(8.0)).children(
                [
                    TlsMode::VerifyFull,
                    TlsMode::VerifyCa,
                    TlsMode::Require,
                    TlsMode::Disable,
                ]
                .into_iter()
                .map(|tm| {
                    select_pill(t, tls_name(tm), w.tls_mode == tm)
                        .id(SharedString::from(format!("tls-{tm:?}")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.vm.wizard.tls_mode = tm;
                            cx.notify();
                        }))
                }),
            );
            col = col.child(field(
                t,
                "TLS",
                Some("Verify full checks the certificate chain and the original host name. It is the default."),
                modes,
            ));
            if w.transport_kind == TransportKindChoice::GcpCloudSql {
                col = col.child(state_banner(
                    t,
                    SemanticTone::Neutral,
                    "Handled by the Cloud SQL Auth Proxy",
                    "The proxy encrypts the connection to Cloud SQL, so this setting is not used for this route.",
                    None,
                ));
            } else if w.tls_mode != TlsMode::VerifyFull {
                col = col.child(state_banner(
                    t,
                    SemanticTone::Warning,
                    "Weaker than the default",
                    tls_explainer(w.tls_mode, "of the database"),
                    Some("Use Verify full unless the server cannot present a certificate for its host name.".to_string()),
                ));
            }
        }

        let readonly_control = if locked {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(lucide(IconName::Lock, 13.0, t.text_secondary))
                .child(toggle_switch(t, true))
                .into_any_element()
        } else {
            toggle_switch(t, w.readonly)
                .id("wiz-ro-toggle")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.wizard.readonly = !this.vm.wizard.readonly;
                    cx.notify();
                }))
                .into_any_element()
        };
        let history_control = toggle_switch(t, w.history_save_sql)
            .id("wiz-hist-toggle")
            .on_click(cx.listener(|this, _, _, cx| {
                this.vm.wizard.history_save_sql = !this.vm.wizard.history_save_sql;
                cx.notify();
            }));

        col.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(type_scale::LABEL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_primary)
                        .child("Safety"),
                )
                .child(
                    rows_card(t)
                        .child(setting_row(
                            t,
                            true,
                            "Read-only",
                            if locked {
                                "Locked on for production by Settings › Privacy & safety."
                            } else {
                                "Blocks writes from the editor, the data grid, and agent plans."
                            },
                            readonly_control,
                        ))
                        .child(setting_row(
                            t,
                            false,
                            "Save SQL text in Activity",
                            "When off, Activity records the run, duration, and status but not the SQL. Off by default for production.",
                            history_control,
                        )),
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

/// Helper tools the route needs: a warning for missing ones, or a quiet confirmation.
fn helper_notice(t: &AstryxTokens, needed: &[&'static str], helpers: &[HelperStatus]) -> Div {
    if helpers.is_empty() {
        return div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(type_scale::SMALL))
            .text_color(t.text_secondary)
            .child(lucide(IconName::LoaderCircle, 14.0, t.text_secondary))
            .child(format!("Checking helper tools: {}…", needed.join(", ")));
    }
    let missing: Vec<&HelperStatus> = needed
        .iter()
        .filter_map(|id| helpers.iter().find(|h| h.helper_id == *id))
        .filter(|h| !h.installed)
        .collect();
    if missing.is_empty() {
        return div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(type_scale::SMALL))
            .text_color(t.text_secondary)
            .child(lucide(IconName::CircleCheck, 14.0, t.success))
            .child(format!("Helper tools found: {}", needed.join(", ")));
    }
    let names: Vec<&str> = missing.iter().map(|h| h.helper_id.as_str()).collect();
    let notes: Vec<&str> = missing
        .iter()
        .map(|h| h.notes.as_str())
        .filter(|n| !n.is_empty())
        .collect();
    div().child(state_banner(
        t,
        SemanticTone::Warning,
        format!(
            "Missing helper{}: {}",
            if names.len() == 1 { "" } else { "s" },
            names.join(", ")
        ),
        "This route needs official command-line tools that were not found on this Mac.",
        Some(if notes.is_empty() {
            "Install them, then check Settings › Helper toolchain.".to_string()
        } else {
            format!(
                "{} Then check Settings › Helper toolchain.",
                notes.join(" ")
            )
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::{draft_from_profile, helpers_needed, parse_connection_string, route_nodes};
    use crate::state::TransportKindChoice;
    use ds_domain::{
        AuthMethod, ConnectionProfile, EngineKind, Environment, TransportHop, TransportPlan,
    };

    #[test]
    fn parses_full_postgres_url() {
        let p =
            parse_connection_string("postgres://alice:s3cret@db.example.com:6543/orders").unwrap();
        assert_eq!(p.engine, EngineKind::Postgres);
        assert_eq!(p.host, "db.example.com");
        assert_eq!(p.port, 6543);
        assert_eq!(p.database.as_deref(), Some("orders"));
        assert_eq!(p.username.as_deref(), Some("alice"));
        assert_eq!(p.password.as_deref(), Some("s3cret"));
        assert_eq!(p.sqlite_path, None);
    }

    #[test]
    fn postgresql_scheme_without_port_uses_engine_default() {
        let p = parse_connection_string("postgresql://bob@localhost/app").unwrap();
        assert_eq!(p.engine, EngineKind::Postgres);
        assert_eq!(p.port, 5432);
        assert_eq!(p.username.as_deref(), Some("bob"));
        assert_eq!(p.password, None);
    }

    #[test]
    fn mysql_without_port_uses_3306_and_ignores_query() {
        let p = parse_connection_string("MySQL://root@10.0.0.5/shop?ssl-mode=REQUIRED").unwrap();
        assert_eq!(p.engine, EngineKind::Mysql);
        assert_eq!(p.port, 3306);
        assert_eq!(p.database.as_deref(), Some("shop"));
    }

    #[test]
    fn host_only_leaves_optional_fields_empty() {
        let p = parse_connection_string("postgres://db.example.com").unwrap();
        assert_eq!(p.host, "db.example.com");
        assert_eq!(p.database, None);
        assert_eq!(p.username, None);
    }

    #[test]
    fn parses_sqlite_paths() {
        let p = parse_connection_string("sqlite:///Users/ab/data/local.sqlite3").unwrap();
        assert_eq!(p.engine, EngineKind::Sqlite);
        assert_eq!(
            p.sqlite_path.as_deref(),
            Some("/Users/ab/data/local.sqlite3")
        );
        let spaced = parse_connection_string("sqlite:///tmp/my%20db.sqlite").unwrap();
        assert_eq!(spaced.sqlite_path.as_deref(), Some("/tmp/my db.sqlite"));
        assert!(parse_connection_string("sqlite://").is_err());
    }

    #[test]
    fn parses_bracketed_ipv6_hosts() {
        let p = parse_connection_string("postgres://ab@[::1]:5433/orders").unwrap();
        assert_eq!(p.host, "::1");
        assert_eq!(p.port, 5433);
        let d = parse_connection_string("mysql://[2001:db8::7]/shop").unwrap();
        assert_eq!(d.host, "2001:db8::7");
        assert_eq!(d.port, 3306);
        assert!(parse_connection_string("postgres://::1:5432/db").is_err());
        assert!(parse_connection_string("postgres://[::1/db").is_err());
    }

    #[test]
    fn decodes_percent_encoding() {
        let p =
            parse_connection_string("postgres://ab%40example.com:p%40ss%2Fw0rd%3A@host/my%20db")
                .unwrap();
        assert_eq!(p.username.as_deref(), Some("ab@example.com"));
        assert_eq!(p.password.as_deref(), Some("p@ss/w0rd:"));
        assert_eq!(p.database.as_deref(), Some("my db"));
        assert!(parse_connection_string("postgres://u:%zz@host/db").is_err());
        assert!(parse_connection_string("postgres://u:%4@host/db").is_err());
        assert!(parse_connection_string("postgres://u:%+5@host/db").is_err());
    }

    #[test]
    fn unencoded_at_in_password_splits_on_last_at() {
        let p = parse_connection_string("postgres://u:p@ss@host/db").unwrap();
        assert_eq!(p.password.as_deref(), Some("p@ss"));
        assert_eq!(p.host, "host");
    }

    #[test]
    fn rejects_bad_input_without_echoing_secrets() {
        for bad in [
            "",
            "not a url",
            "redis://host",
            "postgres:host/db",
            "postgres://u:topsecret@/db",
            "postgres://u:topsecret@host:99999/db",
            "postgres://u:topsecret@host:0/db",
            "postgres://h1,h2/db",
        ] {
            let err = parse_connection_string(bad).unwrap_err();
            assert!(!err.contains("topsecret"), "{bad} leaked: {err}");
            assert!(!err.contains('\u{2014}'));
        }
    }

    #[test]
    fn draft_from_ssh_profile_round_trips() {
        let mut prof = ConnectionProfile::new_network(
            "orders-db",
            EngineKind::Postgres,
            "db.internal",
            5433,
            "orders",
            "app",
            Environment::Staging,
        );
        prof.transport = TransportPlan {
            hops: vec![TransportHop::Ssh {
                host: "bastion.example.com".into(),
                port: 2222,
                username: "ops".into(),
                identity_file: None,
                use_agent: true,
                passphrase_secret_ref: None,
                password_secret_ref: None,
            }],
            ..TransportPlan::direct("db.internal", 5433)
        };
        let d = draft_from_profile(&prof);
        assert_eq!(d.editing_id, Some(prof.id));
        assert_eq!(d.transport_kind, TransportKindChoice::Ssh);
        assert_eq!(d.ssh_host, "bastion.example.com");
        assert_eq!(d.ssh_port, "2222");
        assert!(d.password.is_empty());
        let back = d.to_profile();
        assert_eq!(back.id, prof.id);
        assert_eq!(back.host, "db.internal");
        assert_eq!(back.port, 5433);
        assert_eq!(back.environment, Environment::Staging);
        assert_eq!(back.transport.hops, prof.transport.hops);
    }

    #[test]
    fn helpers_and_route_match_the_transport() {
        assert_eq!(
            helpers_needed(TransportKindChoice::AwsSsm, AuthMethod::AwsRdsIam),
            vec!["aws", "session-manager-plugin"]
        );
        assert!(helpers_needed(TransportKindChoice::Direct, AuthMethod::Password).is_empty());
        let nodes = route_nodes(TransportKindChoice::GcpIapSsh, "vm-1", "10.0.0.9", "5432");
        assert_eq!(
            nodes,
            vec!["Local 127.0.0.1", "IAP vm-1", "SSH", "10.0.0.9:5432"]
        );
    }
}
