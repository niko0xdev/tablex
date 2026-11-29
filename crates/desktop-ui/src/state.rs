//! Typed UI view-model state for Database Studio workspace, tabs, wizard, cloud accounts, and dialogs.

use ds_agent::{AgentCancel, AgentPlan, DetectedAgent, EditorFix, StepPolicy};
use ds_domain::{AgentKind, AgentMode};
use ds_domain::{
    AppSettings, AuthMethod, CloudAccount, CloudIdentityInfo, CloudProvider, ConnectionProfile,
    DiagnosticReport, DiscoveredResource, EngineKind, Environment, HelperStatus, NamespaceMeta,
    QueryHistoryEntry, SchemaObject, SortDirection, TabKind, TableMeta, TlsMode, TransportHop,
    TransportPlan, TypedValue,
};
use ds_engine::{BrowsePage, PendingEditQueue, QueryExecutionResult};
use gpui_kit::component::input::InputState;
use gpui_kit::{Entity, Subscription};
use std::collections::HashMap;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppRoute {
    /// AI-first home and conversation threads.
    Ask,
    /// Data, SQL, and structure canvases (tabs) with the schema explorer.
    Workspace,
    /// Record lookup and foreign-key relation trace.
    Trace,
    /// Connection profiles and cloud accounts.
    CloudAccounts,
    /// Query history.
    QueryHistory,
    Settings,
}

/// Dialogs that float above the current page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalKind {
    ConnectionWizard,
    Diagnostics,
    ReviewStep {
        thread_id: Uuid,
        turn_id: Uuid,
        step: usize,
    },
    /// Find a database through a linked cloud account's CLI sign-in.
    CloudPicker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WizardTab {
    General,
    Connectivity,
    Authentication,
    Advanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKindChoice {
    Direct,
    Ssh,
    Socks5,
    Kubernetes,
    AwsSsm,
    GcpCloudSql,
    GcpIapSsh,
    AzureBastionSsh,
}

impl TransportKindChoice {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Direct => "Direct TCP",
            Self::Ssh => "SSH Tunnel",
            Self::Socks5 => "SOCKS5 Proxy",
            Self::Kubernetes => "Kubernetes Port-Forward",
            Self::AwsSsm => "AWS SSM Port Forward",
            Self::GcpCloudSql => "GCP Cloud SQL Auth Proxy",
            Self::GcpIapSsh => "GCP IAP + SSH Relay",
            Self::AzureBastionSsh => "Azure Bastion + SSH Relay",
        }
    }

    pub const ALL: &'static [Self] = &[
        Self::Direct,
        Self::Ssh,
        Self::Socks5,
        Self::Kubernetes,
        Self::AwsSsm,
        Self::GcpCloudSql,
        Self::GcpIapSsh,
        Self::AzureBastionSsh,
    ];
}

#[derive(Debug, Clone)]
pub struct ConnectionWizardDraft {
    pub editing_id: Option<Uuid>,
    pub tab: WizardTab,
    pub engine: EngineKind,
    pub environment: Environment,
    pub transport_kind: TransportKindChoice,
    pub auth_method: AuthMethod,
    pub tls_mode: TlsMode,
    pub readonly: bool,
    pub remember_secret: bool,
    pub history_save_sql: bool,
    pub cloud_account_id: Option<Uuid>,
    // Field strings synchronized with InputState entities
    pub name: String,
    pub folder: String,
    pub host: String,
    pub port: String,
    pub database: String,
    pub username: String,
    pub password: String,
    pub sqlite_path: String,
    // Transport specifics
    pub ssh_host: String,
    pub ssh_port: String,
    pub ssh_user: String,
    pub ssh_key_path: String,
    pub socks_host: String,
    pub socks_port: String,
    pub kube_namespace: String,
    pub kube_target: String,
    pub aws_region: String,
    pub aws_profile: String,
    pub aws_ssm_target: String,
    pub gcp_connection_name: String,
    pub gcp_private_ip: bool,
    pub gcp_project: String,
    pub gcp_zone: String,
    pub gcp_vm_name: String,
    pub azure_rg: String,
    pub azure_bastion: String,
    pub azure_vm_id: String,
    pub custom_ca_path: String,
}

impl Default for ConnectionWizardDraft {
    fn default() -> Self {
        Self {
            editing_id: None,
            tab: WizardTab::General,
            engine: EngineKind::Postgres,
            environment: Environment::Dev,
            transport_kind: TransportKindChoice::Direct,
            auth_method: AuthMethod::Password,
            tls_mode: TlsMode::VerifyFull,
            readonly: false,
            remember_secret: false,
            history_save_sql: true,
            cloud_account_id: None,
            name: String::new(),
            folder: "Default".to_string(),
            host: "127.0.0.1".to_string(),
            port: "5432".to_string(),
            database: "postgres".to_string(),
            username: "postgres".to_string(),
            password: String::new(),
            sqlite_path: String::new(),
            ssh_host: String::new(),
            ssh_port: "22".to_string(),
            ssh_user: "ubuntu".to_string(),
            ssh_key_path: String::new(),
            socks_host: "127.0.0.1".to_string(),
            socks_port: "1080".to_string(),
            kube_namespace: "default".to_string(),
            kube_target: "svc/postgres".to_string(),
            aws_region: "us-east-1".to_string(),
            aws_profile: "default".to_string(),
            aws_ssm_target: String::new(),
            gcp_connection_name: String::new(),
            gcp_private_ip: false,
            gcp_project: String::new(),
            gcp_zone: "us-central1-a".to_string(),
            gcp_vm_name: String::new(),
            azure_rg: String::new(),
            azure_bastion: String::new(),
            azure_vm_id: String::new(),
            custom_ca_path: String::new(),
        }
    }
}

impl ConnectionWizardDraft {
    pub fn to_profile(&self) -> ConnectionProfile {
        let port = self
            .port
            .trim()
            .parse::<u16>()
            .unwrap_or_else(|_| self.engine.default_port().unwrap_or(5432));

        let mut profile = if self.engine.is_file_based() {
            ConnectionProfile::new_sqlite(
                if self.name.trim().is_empty() {
                    "Local SQLite".to_string()
                } else {
                    self.name.trim().to_string()
                },
                PathBuf::from(self.sqlite_path.trim()),
            )
        } else {
            ConnectionProfile::new_network(
                if self.name.trim().is_empty() {
                    format!("{} ({})", self.engine.display_name(), self.host.trim())
                } else {
                    self.name.trim().to_string()
                },
                self.engine,
                self.host.trim(),
                port,
                self.database.trim(),
                self.username.trim(),
                self.environment,
            )
        };

        if let Some(id) = self.editing_id {
            profile.id = id;
        }
        profile.folder = if self.folder.trim().is_empty() {
            None
        } else {
            Some(self.folder.trim().to_string())
        };
        profile.auth_method = self.auth_method;
        profile.remember_secret = self.remember_secret;
        profile.readonly = self.readonly;
        profile.history_save_sql = self.history_save_sql;
        profile.cloud_account_id = self.cloud_account_id;
        profile.aws_region = if self.aws_region.trim().is_empty() {
            None
        } else {
            Some(self.aws_region.trim().to_string())
        };
        profile.tls_policy.mode = if self.transport_kind == TransportKindChoice::GcpCloudSql {
            TlsMode::LoopbackProxy
        } else {
            self.tls_mode
        };
        profile.tls_policy.custom_ca_path = if self.custom_ca_path.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(self.custom_ca_path.trim()))
        };

        if !self.engine.is_file_based() {
            let hops = match self.transport_kind {
                TransportKindChoice::Direct => vec![TransportHop::Direct],
                TransportKindChoice::Ssh => vec![TransportHop::Ssh {
                    host: self.ssh_host.trim().to_string(),
                    port: self.ssh_port.trim().parse().unwrap_or(22),
                    username: self.ssh_user.trim().to_string(),
                    identity_file: if self.ssh_key_path.trim().is_empty() {
                        None
                    } else {
                        Some(PathBuf::from(self.ssh_key_path.trim()))
                    },
                    use_agent: true,
                    passphrase_secret_ref: None,
                    password_secret_ref: None,
                }],
                TransportKindChoice::Socks5 => vec![TransportHop::Socks5 {
                    proxy_host: self.socks_host.trim().to_string(),
                    proxy_port: self.socks_port.trim().parse().unwrap_or(1080),
                    username: None,
                    password_secret_ref: None,
                    remote_dns: true,
                }],
                TransportKindChoice::Kubernetes => vec![TransportHop::KubernetesPortForward {
                    kubeconfig_path: None,
                    context: None,
                    namespace: self.kube_namespace.trim().to_string(),
                    target: self.kube_target.trim().to_string(),
                    remote_port: port,
                }],
                TransportKindChoice::AwsSsm => vec![TransportHop::AwsSsm {
                    cloud_account_id: self.cloud_account_id,
                    aws_profile: if self.aws_profile.trim().is_empty() {
                        None
                    } else {
                        Some(self.aws_profile.trim().to_string())
                    },
                    region: self.aws_region.trim().to_string(),
                    target_instance_id: self.aws_ssm_target.trim().to_string(),
                }],
                TransportKindChoice::GcpCloudSql => vec![TransportHop::GcpCloudSqlProxy {
                    cloud_account_id: self.cloud_account_id,
                    instance_connection_name: self.gcp_connection_name.trim().to_string(),
                    private_ip: self.gcp_private_ip,
                    auto_iam_authn: self.auth_method == AuthMethod::GcpCloudSqlIam,
                }],
                TransportKindChoice::GcpIapSsh => vec![
                    TransportHop::GcpIapTunnel {
                        cloud_account_id: self.cloud_account_id,
                        project: self.gcp_project.trim().to_string(),
                        zone: self.gcp_zone.trim().to_string(),
                        instance_name: self.gcp_vm_name.trim().to_string(),
                        remote_port: 22,
                    },
                    TransportHop::Ssh {
                        host: "127.0.0.1".to_string(),
                        port: 22,
                        username: self.ssh_user.trim().to_string(),
                        identity_file: if self.ssh_key_path.trim().is_empty() {
                            None
                        } else {
                            Some(PathBuf::from(self.ssh_key_path.trim()))
                        },
                        use_agent: true,
                        passphrase_secret_ref: None,
                        password_secret_ref: None,
                    },
                ],
                TransportKindChoice::AzureBastionSsh => vec![
                    TransportHop::AzureBastion {
                        cloud_account_id: self.cloud_account_id,
                        subscription_id: None,
                        resource_group: self.azure_rg.trim().to_string(),
                        bastion_name: self.azure_bastion.trim().to_string(),
                        target_resource_id: self.azure_vm_id.trim().to_string(),
                        remote_port: 22,
                    },
                    TransportHop::Ssh {
                        host: "127.0.0.1".to_string(),
                        port: 22,
                        username: self.ssh_user.trim().to_string(),
                        identity_file: if self.ssh_key_path.trim().is_empty() {
                            None
                        } else {
                            Some(PathBuf::from(self.ssh_key_path.trim()))
                        },
                        use_agent: true,
                        passphrase_secret_ref: None,
                        password_secret_ref: None,
                    },
                ],
            };
            profile.transport = TransportPlan {
                id: Uuid::new_v4(),
                hops,
                original_host: self.host.trim().to_string(),
                original_port: port,
                timeout_secs: 20,
            };
        }

        profile
    }
}

#[derive(Debug, Clone)]
pub struct OpenWorkspaceTab {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub title: String,
    pub kind: TabKind,
    pub namespace: Option<String>,
    pub table: Option<String>,
    pub dirty: bool,
    pub browse_page: Option<BrowsePage>,
    pub table_meta: Option<TableMeta>,
    pub sort_by: Option<(String, SortDirection)>,
    pub page_size: usize,
    pub page_offset: usize,
    pub selected_cell: Option<(usize, usize)>,
    pub pending_edits: PendingEditQueue,
    pub sql_text: String,
    pub query_result: Option<QueryExecutionResult>,
    pub running_query: bool,
    pub show_pending_panel: bool,
    pub status_message: Option<String>,
}

impl OpenWorkspaceTab {
    pub fn new_sql(profile_id: Uuid, idx: usize) -> Self {
        Self {
            id: Uuid::new_v4(),
            profile_id,
            title: format!("Query {idx}"),
            kind: TabKind::Sql,
            namespace: None,
            table: None,
            dirty: false,
            browse_page: None,
            table_meta: None,
            sort_by: None,
            page_size: 100,
            page_offset: 0,
            selected_cell: None,
            pending_edits: PendingEditQueue::new(),
            sql_text: "SELECT 1 AS status;".to_string(),
            query_result: None,
            running_query: false,
            show_pending_panel: false,
            status_message: None,
        }
    }

    pub fn new_table(profile_id: Uuid, namespace: String, table: String, page_size: usize) -> Self {
        Self {
            id: Uuid::new_v4(),
            profile_id,
            title: table.clone(),
            kind: TabKind::Data,
            namespace: Some(namespace),
            table: Some(table),
            dirty: false,
            browse_page: None,
            table_meta: None,
            sort_by: None,
            page_size,
            page_offset: 0,
            selected_cell: None,
            pending_edits: PendingEditQueue::new(),
            sql_text: String::new(),
            query_result: None,
            running_query: false,
            show_pending_panel: false,
            status_message: None,
        }
    }

    pub fn selected_cell_value(&self) -> Option<(String, TypedValue)> {
        let (r, c) = self.selected_cell?;
        let page = self.browse_page.as_ref()?;
        let col_name = page.columns.get(c)?.name.clone();
        let val = page.rows.get(r)?.cells.get(c)?.clone();
        Some((col_name, val))
    }
}

#[derive(Debug, Default)]
pub struct ExplorerCache {
    pub namespaces: HashMap<Uuid, Vec<NamespaceMeta>>,
    pub objects: HashMap<(Uuid, String), Vec<SchemaObject>>,
}

#[derive(Debug, Default)]
pub struct CloudViewState {
    pub accounts: Vec<CloudAccount>,
    pub selected_provider: Option<CloudProvider>,
    pub verified_identities: HashMap<Uuid, CloudIdentityInfo>,
    pub discovered_dbs: Vec<DiscoveredResource>,
    pub discovered_jumps: Vec<DiscoveredResource>,
    pub permission_warning: Option<String>,
    pub status_message: Option<String>,
    pub loading: bool,
}

#[derive(Debug, Default)]
pub struct DiagnosticsViewState {
    pub running: bool,
    pub report: Option<DiagnosticReport>,
    pub exported_path: Option<String>,
}

/// Execution state of one proposed plan step.
#[derive(Debug, Clone)]
pub enum StepStatus {
    Proposed,
    Running,
    Done(Box<QueryExecutionResult>),
    Failed(String),
    Skipped,
}

#[derive(Debug, Clone)]
pub struct StepRun {
    pub policy: StepPolicy,
    pub status: StepStatus,
    pub show_sql: bool,
}

#[derive(Debug, Clone)]
pub enum TurnStatus {
    Planning,
    Ready,
    Summarising,
    Failed {
        message: String,
        remediation: Option<String>,
    },
    /// The user stopped planning; the agent process was killed and nothing ran.
    Stopped,
}

/// One question and the agent's plan for it.
#[derive(Debug, Clone)]
pub struct ThreadTurn {
    pub id: Uuid,
    pub question: String,
    pub asked_at: chrono::DateTime<chrono::Utc>,
    pub status: TurnStatus,
    pub plan: Option<AgentPlan>,
    pub steps: Vec<StepRun>,
    pub summary: Option<String>,
    pub summary_follow_ups: Vec<String>,
    /// Tables in the schema context the agent is planning from, once it is known.
    pub planning_tables: Option<usize>,
}

/// A conversation bound to one connection profile and one local agent.
#[derive(Debug, Clone)]
pub struct AgentThread {
    pub id: Uuid,
    pub title: String,
    pub profile_id: Option<Uuid>,
    pub agent: AgentKind,
    /// Model of the latest planning run, as chosen in Settings; `None` is the agent's default.
    pub model: Option<String>,
    pub mode: AgentMode,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub turns: Vec<ThreadTurn>,
}

impl AgentThread {
    pub fn needs_review(&self) -> bool {
        self.turns.iter().any(|t| {
            t.steps.iter().any(|s| {
                matches!(s.status, StepStatus::Proposed)
                    && matches!(s.policy, StepPolicy::NeedsApproval)
            })
        })
    }

    pub fn is_busy(&self) -> bool {
        self.turns.iter().any(|t| {
            matches!(t.status, TurnStatus::Planning | TurnStatus::Summarising)
                || t.steps
                    .iter()
                    .any(|s| matches!(s.status, StepStatus::Running))
        })
    }
}

/// Agent integration state: detected CLIs, the selected agent and mode, and threads.
#[derive(Debug, Default)]
pub struct AskState {
    pub agents: Vec<DetectedAgent>,
    pub detecting: bool,
    pub selected_agent: Option<AgentKind>,
    pub mode: AgentMode,
    pub threads: Vec<AgentThread>,
    pub active_thread_id: Option<Uuid>,
    pub show_agent_picker: bool,
    pub show_profile_picker: bool,
    /// Stop handles for turns that are planning, by turn id.
    pub planning_cancels: HashMap<Uuid, AgentCancel>,
    /// Inline "Fix with agent" suggestions in SQL editor tabs, by tab id.
    pub editor_fixes: HashMap<Uuid, EditorFixState>,
    /// The open write review dialog.
    pub review: Option<ReviewState>,
    /// How each reviewed write ended, by (turn id, step index).
    pub write_outcomes: HashMap<(Uuid, usize), WriteOutcome>,
    /// The user closed the chat's Context panel.
    pub hide_context: bool,
}

impl AskState {
    pub fn active_thread(&self) -> Option<&AgentThread> {
        let id = self.active_thread_id?;
        self.threads.iter().find(|t| t.id == id)
    }

    pub fn thread_mut(&mut self, id: Uuid) -> Option<&mut AgentThread> {
        self.threads.iter_mut().find(|t| t.id == id)
    }

    pub fn agent(&self, kind: AgentKind) -> Option<&DetectedAgent> {
        self.agents.iter().find(|a| a.kind == kind)
    }

    /// The agent to use: the selected one if installed, else the first installed one.
    pub fn resolved_agent(&self) -> Option<&DetectedAgent> {
        self.selected_agent
            .and_then(|k| self.agent(k))
            .filter(|a| a.is_available())
            .or_else(|| self.agents.iter().find(|a| a.is_available()))
    }
}

/// The agent's suggested fix for a failed SQL editor run.
#[derive(Debug, Clone)]
pub enum EditorFixState {
    /// The agent is working on it; `cancel` stops it when the card is dismissed.
    Asking {
        agent: AgentKind,
        cancel: AgentCancel,
    },
    /// A suggestion for the editor text the fix was asked for (`original`).
    Ready {
        agent: AgentKind,
        original: String,
        fix: EditorFix,
        asked_at: chrono::DateTime<chrono::Utc>,
    },
    /// No usable suggestion.
    Failed {
        agent: AgentKind,
        message: String,
        remediation: Option<String>,
    },
}

/// Row estimate shown in the review dialog. Never a guess: either the database planner's
/// estimate or a plain "Not estimated" with the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowEstimate {
    Pending,
    Rows(u64),
    NotEstimated(String),
}

/// How a reviewed write ended. Writes are never retried automatically.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteOutcome {
    /// The statement failed inside a transaction that was then rolled back.
    RolledBack { error: String },
    /// The statement failed and rolling back also failed, so the state is unclear.
    RollbackFailed {
        error: String,
        rollback_error: String,
    },
    /// The statement failed and did not run inside a transaction.
    FailedWithoutTransaction { error: String, reason: String },
    /// The statement ran but the commit was rejected.
    CommitFailed { error: String },
    /// The connection dropped during COMMIT: the outcome is unknown.
    CommitUnknown { error: String },
    /// Nothing ran (not connected, a transaction could not start, or another was open).
    NotStarted { error: String },
}

impl WriteOutcome {
    /// Headline for the review dialog and the step card.
    pub fn title(&self) -> &'static str {
        match self {
            Self::RolledBack { .. } => "The change failed and was rolled back",
            Self::RollbackFailed { .. } => "The change failed and the rollback failed too",
            Self::FailedWithoutTransaction { .. } => "The change failed",
            Self::CommitFailed { .. } => "The commit failed",
            Self::CommitUnknown { .. } => "Outcome unknown",
            Self::NotStarted { .. } => "The change did not start",
        }
    }

    /// The database error, as reported.
    pub fn error(&self) -> &str {
        match self {
            Self::RolledBack { error }
            | Self::RollbackFailed { error, .. }
            | Self::FailedWithoutTransaction { error, .. }
            | Self::CommitFailed { error }
            | Self::CommitUnknown { error }
            | Self::NotStarted { error } => error,
        }
    }

    /// What it means for the data, stated without guessing.
    pub fn consequence(&self, target: &str) -> String {
        match self {
            Self::RolledBack { .. } => {
                "Nothing was written: the transaction was rolled back. Writes are never retried automatically.".to_string()
            }
            Self::RollbackFailed { rollback_error, .. } => format!(
                "Rolling back also failed ({rollback_error}), so Database Studio cannot tell what was kept. Reconnect and check {target} before trying again."
            ),
            Self::FailedWithoutTransaction { reason, .. } => format!(
                "It did not run inside a transaction ({reason}), so check {target} for partial changes before trying again."
            ),
            Self::CommitFailed { .. } => format!(
                "The database rejected the commit. Check {target} before trying again; writes are never retried automatically."
            ),
            Self::CommitUnknown { .. } => format!(
                "The connection dropped while committing, so Database Studio cannot tell whether the change was saved. Reconnect and check {target} before trying again."
            ),
            Self::NotStarted { .. } => "Nothing ran on the database.".to_string(),
        }
    }

    /// One line for the step card.
    pub fn summary(&self, target: &str) -> String {
        format!(
            "{}: {} {}",
            self.title(),
            self.error(),
            self.consequence(target)
        )
    }
}

/// State of the write review dialog (`ModalKind::ReviewStep`).
pub struct ReviewState {
    pub thread_id: Uuid,
    pub turn_id: Uuid,
    pub step: usize,
    pub estimate: RowEstimate,
    /// Where the user types the target name to confirm a destructive write.
    pub confirm_input: Option<Entity<InputState>>,
    /// True after "Review again": the last failure is acknowledged and the review starts over.
    pub failure_acknowledged: bool,
    pub _confirm_subscription: Option<Subscription>,
}

impl std::fmt::Debug for ReviewState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReviewState")
            .field("thread_id", &self.thread_id)
            .field("turn_id", &self.turn_id)
            .field("step", &self.step)
            .field("estimate", &self.estimate)
            .field("failure_acknowledged", &self.failure_acknowledged)
            .finish_non_exhaustive()
    }
}

impl ReviewState {
    pub fn is_for(&self, thread_id: Uuid, turn_id: Uuid, step: usize) -> bool {
        self.thread_id == thread_id && self.turn_id == turn_id && self.step == step
    }
}

#[derive(Debug, Default)]
pub struct AppViewModel {
    pub route: Option<AppRoute>,
    pub modal: Option<ModalKind>,
    pub ask: AskState,
    pub settings: AppSettings,
    pub profiles: Vec<ConnectionProfile>,
    pub active_profile_ids: Vec<Uuid>,
    pub selected_profile_id: Option<Uuid>,
    pub explorer: ExplorerCache,
    pub tabs: Vec<OpenWorkspaceTab>,
    pub active_tab_id: Option<Uuid>,
    pub wizard: ConnectionWizardDraft,
    pub cloud: CloudViewState,
    pub diagnostics: DiagnosticsViewState,
    pub history: Vec<QueryHistoryEntry>,
    pub helpers: Vec<HelperStatus>,
    pub show_inspector: bool,
    pub show_command_palette: bool,
    pub pending_destructive_confirm: Option<String>,
    pub banner_error: Option<(String, Option<String>)>,
    pub banner_info: Option<String>,
    pub last_query_ms: Option<u64>,
    /// Profiles being connected: `None` until the orchestrator reports its first stage.
    pub connecting: HashMap<Uuid, Option<ds_domain::ConnectProgress>>,
    /// Keyboard selection in the `⌘K` palette and the query it belongs to.
    pub palette_selected: usize,
    pub palette_selected_query: String,
    /// Saved SQL drafts, loaded when the palette opens (never read during rendering).
    pub palette_drafts: Vec<ds_domain::WorkspaceTab>,
    /// Record trace state per connection profile.
    pub trace_by_profile: HashMap<Uuid, TraceState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TraceLookupPhase {
    #[default]
    Idle,
    Searching,
    Done,
    /// Stopped before it finished (a new search, leaving Record trace, or a disconnect).
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TraceSideTab {
    #[default]
    Timeline,
    RowDetails,
    Reads,
}

#[derive(Debug, Clone)]
pub struct TraceLookupMatch {
    pub candidate: ds_investigate::LookupCandidate,
    pub rows: Vec<ds_investigate::TraceRow>,
    pub more: bool,
    pub elapsed_ms: u64,
    pub sql: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct TraceState {
    pub probe: String,
    pub tables: Vec<TableMeta>,
    pub relations: Vec<ds_investigate::Relation>,
    pub phase: TraceLookupPhase,
    /// How much of the schema the last lookup covered; `None` until one finishes.
    pub coverage: Option<ds_investigate::LookupCoverage>,
    pub matches: Vec<TraceLookupMatch>,
    pub lookup_log: Vec<ds_investigate::QueryLogEntry>,
    pub trace: Option<ds_investigate::Trace>,
    pub selected_node: Option<usize>,
    pub side_tab: TraceSideTab,
    /// Connection generation `tables` and `relations` were described under. A trace planned
    /// under an older generation is not followed after a reconnect.
    pub generation: u64,
    pub lookup_seq: u64,
    pub trace_seq: u64,
    /// Stops the running lookup's reads.
    pub lookup_cancel: Option<ds_engine::ReadCancel>,
    /// Stops the current trace's relation reads.
    pub trace_cancel: Option<ds_engine::ReadCancel>,
}

impl TraceState {
    /// Stops every read this state started. Idempotent.
    pub fn stop_reads(&mut self) {
        if let Some(c) = self.lookup_cancel.take() {
            c.cancel();
        }
        self.stop_trace_reads();
    }

    /// Stops the current trace's relation reads, as when the trace is replaced or closed.
    pub fn stop_trace_reads(&mut self) {
        if let Some(c) = self.trace_cancel.take() {
            c.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn agent(kind: AgentKind, installed: bool) -> DetectedAgent {
        DetectedAgent {
            kind,
            path: installed.then(|| PathBuf::from(format!("/opt/bin/{}", kind.binary_name()))),
            version: None,
            sign_in: ds_agent::SignInState::Ready,
        }
    }

    fn turn_with(steps: Vec<StepRun>) -> ThreadTurn {
        ThreadTurn {
            id: Uuid::new_v4(),
            question: "How many orders?".to_string(),
            asked_at: chrono::Utc::now(),
            status: TurnStatus::Ready,
            plan: None,
            steps,
            summary: None,
            summary_follow_ups: Vec::new(),
            planning_tables: None,
        }
    }

    fn thread_with(steps: Vec<StepRun>) -> AgentThread {
        AgentThread {
            id: Uuid::new_v4(),
            title: "Orders".to_string(),
            profile_id: None,
            agent: AgentKind::ClaudeCode,
            model: None,
            mode: AgentMode::Plan,
            created_at: chrono::Utc::now(),
            turns: vec![turn_with(steps)],
        }
    }

    #[test]
    fn resolved_agent_prefers_the_selected_installed_agent() {
        let mut ask = AskState {
            agents: vec![
                agent(AgentKind::ClaudeCode, true),
                agent(AgentKind::CodexCli, true),
                agent(AgentKind::GeminiCli, false),
            ],
            ..Default::default()
        };
        assert_eq!(
            ask.resolved_agent().map(|a| a.kind),
            Some(AgentKind::ClaudeCode)
        );
        ask.selected_agent = Some(AgentKind::CodexCli);
        assert_eq!(
            ask.resolved_agent().map(|a| a.kind),
            Some(AgentKind::CodexCli)
        );
        // A selected agent that is not installed falls back to the first installed one.
        ask.selected_agent = Some(AgentKind::GeminiCli);
        assert_eq!(
            ask.resolved_agent().map(|a| a.kind),
            Some(AgentKind::ClaudeCode)
        );
        ask.agents = vec![agent(AgentKind::OpenCode, false)];
        assert!(ask.resolved_agent().is_none());
    }

    #[test]
    fn threads_report_review_and_busy_states() {
        let waiting = StepRun {
            policy: StepPolicy::NeedsApproval,
            status: StepStatus::Proposed,
            show_sql: false,
        };
        let blocked = StepRun {
            policy: StepPolicy::Blocked {
                reason: "production".to_string(),
            },
            status: StepStatus::Proposed,
            show_sql: true,
        };
        let running = StepRun {
            policy: StepPolicy::AutoRun,
            status: StepStatus::Running,
            show_sql: false,
        };
        assert!(thread_with(vec![waiting.clone()]).needs_review());
        assert!(!thread_with(vec![blocked]).needs_review());
        assert!(thread_with(vec![running]).is_busy());
        assert!(!thread_with(vec![waiting]).is_busy());

        let mut planning = thread_with(Vec::new());
        planning.turns[0].status = TurnStatus::Planning;
        assert!(planning.is_busy());
        planning.turns[0].status = TurnStatus::Stopped;
        assert!(!planning.is_busy());
    }

    #[test]
    fn write_outcomes_only_claim_a_rollback_when_one_happened() {
        let rolled = WriteOutcome::RolledBack {
            error: "relation \"x\" does not exist".to_string(),
        };
        assert_eq!(rolled.title(), "The change failed and was rolled back");
        assert!(rolled.summary("orders").contains("relation"));
        let plain = WriteOutcome::FailedWithoutTransaction {
            error: "e".to_string(),
            reason: "MySQL commits schema changes immediately".to_string(),
        };
        assert!(!plain.title().contains("rolled back"));
        assert!(plain.consequence("orders").contains("partial changes"));
        let unknown = WriteOutcome::CommitUnknown {
            error: "closed".to_string(),
        };
        assert!(!unknown.consequence("orders").contains("rolled back"));
    }
}
