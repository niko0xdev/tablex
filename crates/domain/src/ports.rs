use async_trait::async_trait;
use std::sync::Arc;
use tokio::sync::mpsc;

use crate::cloud::{CloudAccount, CloudIdentityInfo, DiscoveryPage, HelperStatus};
use crate::connection::{
    ConnectionProfile, EngineKind, ReadOnlyEnforcement, ResolvedEndpoint, TransactionState,
    TransportPlan, TunnelLease,
};
use crate::error::AppResult;
use crate::metadata::{EngineCapabilities, NamespaceMeta, SchemaObject, TableMeta};
use crate::query::{QueryEvent, QueryMetrics};
use crate::value::{SecretString, TypedValue};

/// Credential store contract backed by macOS Keychain (and ephemeral memory for non-persisted prompts).
pub trait SecretStore: Send + Sync {
    fn put_persistent(&self, handle: &str, secret: &SecretString) -> AppResult<()>;
    fn get(&self, handle: &str) -> AppResult<Option<SecretString>>;
    fn delete(&self, handle: &str) -> AppResult<()>;
    fn put_ephemeral(&self, handle: &str, secret: &SecretString) -> AppResult<()>;
}

/// Parameters for executing a query with bounded streaming backpressure.
#[derive(Debug, Clone)]
pub struct ExecuteOptions {
    pub job_id: uuid::Uuid,
    pub generation: u64,
    pub batch_rows: usize,
    pub batch_max_bytes: usize,
    pub preview_row_cap: usize,
    pub preview_byte_cap: usize,
    pub timeout_secs: u64,
    /// Who started the query, recorded in Activity. `None` when unknown.
    pub source: Option<crate::workspace::QuerySource>,
}

impl Default for ExecuteOptions {
    fn default() -> Self {
        Self {
            job_id: uuid::Uuid::new_v4(),
            generation: 1,
            batch_rows: 512,
            batch_max_bytes: 4 * 1024 * 1024,
            preview_row_cap: 10_000,
            preview_byte_cap: 32 * 1024 * 1024,
            timeout_secs: 60,
            source: None,
        }
    }
}

/// Active physical database session bound to a driver implementation.
#[async_trait]
pub trait DatabaseSession: Send + Sync {
    fn engine(&self) -> EngineKind;
    fn capabilities(&self) -> EngineCapabilities;
    fn readonly_enforcement(&self) -> ReadOnlyEnforcement;
    fn transaction_state(&self) -> TransactionState;

    /// Validates liveness with a safe read-only probe (`SELECT 1`).
    async fn ping(&self) -> AppResult<()>;

    /// Executes a SQL statement (optionally parameterized) and streams bounded batches.
    async fn execute_stream(
        &self,
        sql: &str,
        params: &[TypedValue],
        options: ExecuteOptions,
        tx: mpsc::Sender<QueryEvent>,
    ) -> AppResult<QueryMetrics>;

    /// Executes a non-streaming DML/DDL statement returning affected rows.
    async fn execute_dml(&self, sql: &str, params: &[TypedValue]) -> AppResult<u64>;

    /// Requests cancellation of the currently active query on this session.
    async fn cancel_active(&self) -> AppResult<()>;

    async fn begin_transaction(&self, read_only: bool) -> AppResult<()>;
    async fn commit_transaction(&self) -> AppResult<()>;
    async fn rollback_transaction(&self) -> AppResult<()>;

    async fn list_namespaces(&self) -> AppResult<Vec<NamespaceMeta>>;
    async fn list_objects(&self, namespace: &str) -> AppResult<Vec<SchemaObject>>;
    async fn describe_table(&self, namespace: &str, table: &str) -> AppResult<TableMeta>;

    async fn close(&self) -> AppResult<()>;
}

/// Factory contract for opening engine-specific sessions.
#[async_trait]
pub trait DatabaseDriver: Send + Sync {
    fn engine(&self) -> EngineKind;
    fn capabilities(&self) -> EngineCapabilities;

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        endpoint: &ResolvedEndpoint,
        secret: Option<&SecretString>,
    ) -> AppResult<Arc<dyn DatabaseSession>>;
}

/// Transport provider contract managing direct TCP or supervised tunnel leases.
#[async_trait]
pub trait TransportProvider: Send + Sync {
    fn validate(&self, plan: &TransportPlan) -> AppResult<()>;
    async fn acquire(
        &self,
        plan: &TransportPlan,
        principal: &str,
        generation: u64,
    ) -> AppResult<TunnelLease>;
    async fn health(&self, lease_id: uuid::Uuid) -> AppResult<bool>;
    async fn release(&self, lease_id: uuid::Uuid) -> AppResult<()>;
    async fn release_all(&self);
}

/// Cloud identity & discovery provider contracts.
#[async_trait]
pub trait IdentityProvider: Send + Sync {
    async fn resolve_existing(&self, account: &CloudAccount) -> AppResult<CloudIdentityInfo>;
    async fn interactive_login(&self, account: &CloudAccount) -> AppResult<CloudIdentityInfo>;
    async fn db_auth_token(
        &self,
        account: &CloudAccount,
        profile: &ConnectionProfile,
    ) -> AppResult<SecretString>;
}

#[async_trait]
pub trait CloudDiscoveryProvider: Send + Sync {
    async fn discover_databases(
        &self,
        account: &CloudAccount,
        cursor: Option<&str>,
    ) -> AppResult<DiscoveryPage>;
    async fn discover_jump_targets(
        &self,
        account: &CloudAccount,
        cursor: Option<&str>,
    ) -> AppResult<DiscoveryPage>;
}

/// Official external helper verification & lifecycle contract.
#[async_trait]
pub trait ToolchainSupervisor: Send + Sync {
    async fn detect_all(&self) -> Vec<HelperStatus>;
    async fn detect_helper(&self, helper_id: &str) -> HelperStatus;
}
