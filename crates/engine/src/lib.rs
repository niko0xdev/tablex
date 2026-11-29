//! Application engine layer: connection orchestrator, metadata service, query runner,
//! virtual data grid + safe pending edits, and streaming import/export.

pub mod grid;
pub mod io;
pub mod metadata;
pub mod orchestrator;
pub mod query;

pub use grid::{BrowsePage, DataGridService, PendingEditQueue};
pub use io::{CsvImportPreview, ExportFormat, ExportOptions, ImportExportService};
pub use metadata::MetadataEngine;
pub use orchestrator::{ActiveConnection, ConnectionOrchestrator};
pub use query::{QueryExecutionResult, QueryService, ReadCancel};

use ds_cloud::CloudRegistry;
use ds_credential_store::KeychainSecretStore;
use ds_db_drivers::DriverRegistry;
use ds_domain::{AppResult, ConnectionProfile, SecretStore, TransportProvider};
use ds_local_storage::{
    DEFAULT_BUNDLE_ID, LEGACY_BUNDLE_IDS, LegacyMigration, LocalRepository,
    migrate_legacy_app_support,
};
use ds_transport::{DefaultToolchainSupervisor, DefaultTransportProvider};
use std::sync::Arc;

/// Root composition container wired once at application startup.
pub struct AppServices {
    pub repo: Arc<LocalRepository>,
    pub secrets: Arc<dyn SecretStore>,
    pub toolchain: Arc<DefaultToolchainSupervisor>,
    pub transport: Arc<DefaultTransportProvider>,
    pub clouds: Arc<CloudRegistry>,
    pub drivers: Arc<DriverRegistry>,
    pub orchestrator: Arc<ConnectionOrchestrator>,
    pub metadata: Arc<MetadataEngine>,
    pub query: Arc<QueryService>,
    pub grid: Arc<DataGridService>,
    pub io: Arc<ImportExportService>,
}

impl AppServices {
    pub fn bootstrap_production() -> AppResult<Arc<Self>> {
        // Data saved under an earlier bundle identifier (Database Studio) moves to the current
        // folder before the state database is opened; Keychain items move on first read.
        match migrate_legacy_app_support(DEFAULT_BUNDLE_ID, LEGACY_BUNDLE_IDS)? {
            LegacyMigration::Moved { .. } => {
                tracing::info!("Moved app data from an earlier bundle identifier")
            }
            LegacyMigration::AlreadyPresent | LegacyMigration::NothingToMigrate => {}
        }
        let repo = Arc::new(LocalRepository::open_default(DEFAULT_BUNDLE_ID)?);
        let secrets: Arc<dyn SecretStore> = Arc::new(KeychainSecretStore::default());
        Ok(Self::from_parts(repo, secrets))
    }

    pub fn from_parts(repo: Arc<LocalRepository>, secrets: Arc<dyn SecretStore>) -> Arc<Self> {
        let toolchain = Arc::new(DefaultToolchainSupervisor::new());
        let transport = Arc::new(DefaultTransportProvider::new(toolchain.clone()));
        let clouds = Arc::new(CloudRegistry::new(toolchain.clone()));
        let drivers = Arc::new(DriverRegistry::with_p0_drivers());
        let orchestrator = Arc::new(ConnectionOrchestrator::new(
            repo.clone(),
            secrets.clone(),
            transport.clone(),
            clouds.clone(),
            drivers.clone(),
        ));
        let metadata = Arc::new(MetadataEngine::new(std::time::Duration::from_secs(60)));
        let query = Arc::new(QueryService::new(repo.clone()));
        let grid = Arc::new(DataGridService::new());
        let io = Arc::new(ImportExportService::new());

        Arc::new(Self {
            repo,
            secrets,
            toolchain,
            transport,
            clouds,
            drivers,
            orchestrator,
            metadata,
            query,
            grid,
            io,
        })
    }

    /// Deletes a saved connection: disconnects it, removes the secrets it owns from the
    /// Keychain and session memory, then removes the profile. When a secret cannot be removed
    /// the profile is kept, so no Keychain item is left without a connection that names it.
    pub async fn delete_profile(&self, profile: &ConnectionProfile) -> AppResult<()> {
        let _ = self.orchestrator.disconnect(profile.id).await;
        self.metadata.invalidate_profile(profile.id).await;
        ds_credential_store::delete_profile_secrets(self.secrets.as_ref(), profile)?;
        self.repo.delete_profile(profile.id)
    }

    /// Cleanly disconnects all active sessions and terminates all owned helper subprocesses.
    pub async fn shutdown(&self) {
        self.orchestrator.disconnect_all().await;
        self.transport.release_all().await;
    }
}
