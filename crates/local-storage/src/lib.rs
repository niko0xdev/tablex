//! Local SQLite repository for non-secret profiles, cloud account metadata, SSH known_hosts,
//! query history, drafts, and settings.
//!
//! Security & reliability guarantees:
//! - Located under `~/Library/Application Support/<bundle-id>/state.sqlite3` with `0700`/`0600` perms.
//! - WAL journal mode, `foreign_keys = ON`, `busy_timeout = 5000`, serialized writer mutex.
//! - Atomic versioned migrations with pre-migration backup snapshot.
//! - Never stores plaintext credentials or result rows.

use chrono::{DateTime, Duration, Utc};
use ds_domain::{
    AppError, AppResult, AppSettings, CloudAccount, ConnectionProfile, QueryHistoryEntry,
    QueryStatus, WorkspaceTab,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use uuid::Uuid;

pub const DEFAULT_BUNDLE_ID: &str = "dev.tablex.app";
/// Bundle identifiers the app shipped under before, newest first. Their app support folders
/// are used as the source for the first-launch state snapshot.
pub const LEGACY_BUNDLE_IDS: &[&str] = &["dev.databasestudio.app"];
const CURRENT_SCHEMA_VERSION: i64 = 2;

/// Outcome of looking for app support data left by an earlier bundle identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacyMigration {
    /// The folder for the current identifier already exists, so nothing was touched.
    AlreadyPresent,
    /// No state database from an earlier identifier was found.
    NothingToMigrate,
    /// A consistent snapshot of the earlier state database was installed.
    Copied { from: PathBuf, to: PathBuf },
}

/// Takes a consistent snapshot of the previous state database on first launch.
/// Saved profiles, settings, and history carry over while the old app retains its own files.
pub fn migrate_legacy_app_support(
    bundle_id: &str,
    legacy_ids: &[&str],
) -> AppResult<LegacyMigration> {
    let current = default_state_path(bundle_id);
    let Some(parent) = current.parent() else {
        return Ok(LegacyMigration::NothingToMigrate);
    };
    let Some(base) = parent.parent() else {
        return Ok(LegacyMigration::NothingToMigrate);
    };
    migrate_legacy_dir(base, bundle_id, legacy_ids)
}

/// `migrate_legacy_app_support` for an explicit base folder (the folder that holds one
/// subfolder per bundle identifier).
pub fn migrate_legacy_dir(
    base: &Path,
    bundle_id: &str,
    legacy_ids: &[&str],
) -> AppResult<LegacyMigration> {
    let to = base.join(bundle_id);
    match std::fs::symlink_metadata(&to) {
        Ok(_) => return Ok(LegacyMigration::AlreadyPresent),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(AppError::local_storage(format!(
                "Unable to inspect app data: {error}"
            )));
        }
    }

    for legacy in legacy_ids {
        let from = base.join(legacy);
        match std::fs::symlink_metadata(&from) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(AppError::local_storage(format!(
                    "Unable to inspect legacy app data: {error}"
                )));
            }
        }
        let source = from.join("state.sqlite3");
        match std::fs::symlink_metadata(&source) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(AppError::local_storage(format!(
                    "Unable to inspect legacy state: {error}"
                )));
            }
        }
        let snapshot_error = |error: &dyn std::fmt::Display| {
            AppError::local_storage(format!("Unable to migrate legacy state: {error}"))
        };
        let mut staging = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            staging.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let staging = staging
            .tempdir_in(base)
            .map_err(|error| snapshot_error(&error))?;
        let staged_db = staging.path().join("state.sqlite3");
        let conn = Connection::open_with_flags(&source, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|error| snapshot_error(&error))?;
        conn.backup(rusqlite::MAIN_DB, &staged_db, rusqlite::backup::NO_PROGRESS)
            .map_err(|error| snapshot_error(&error))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&staged_db, std::fs::Permissions::from_mode(0o600))
                .map_err(|error| snapshot_error(&error))?;
        }
        // Publish the complete snapshot in one step. A parallel first launch can win the rename.
        if let Err(error) = std::fs::rename(staging.path(), &to) {
            if std::fs::symlink_metadata(&to).is_ok() {
                return Ok(LegacyMigration::AlreadyPresent);
            }
            return Err(snapshot_error(&error));
        }
        return Ok(LegacyMigration::Copied { from, to });
    }
    Ok(LegacyMigration::NothingToMigrate)
}

pub fn default_state_path(bundle_id: &str) -> PathBuf {
    if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
        #[cfg(target_os = "macos")]
        {
            return home
                .join("Library")
                .join("Application Support")
                .join(bundle_id)
                .join("state.sqlite3");
        }
        #[cfg(not(target_os = "macos"))]
        {
            return home
                .join(".local")
                .join("share")
                .join(bundle_id)
                .join("state.sqlite3");
        }
    }
    std::env::temp_dir().join(bundle_id).join("state.sqlite3")
}

pub struct LocalRepository {
    conn: Mutex<Connection>,
    path: PathBuf,
}

impl LocalRepository {
    pub fn open_default(bundle_id: &str) -> AppResult<Self> {
        Self::open_at(default_state_path(bundle_id))
    }

    pub fn open_at(path: PathBuf) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                AppError::local_storage(format!("Failed to create app support directory: {e}"))
            })?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }

        let mut conn = Connection::open(&path)
            .map_err(|e| AppError::local_storage(format!("Failed to open local state DB: {e}")))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }

        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA synchronous = NORMAL;",
        )
        .map_err(|e| AppError::local_storage(format!("Failed to configure SQLite pragmas: {e}")))?;

        run_migrations(&mut conn, &path)?;

        Ok(Self {
            conn: Mutex::new(conn),
            path,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lock(&self) -> AppResult<std::sync::MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| AppError::local_storage("Local repository mutex poisoned"))
    }

    // --- Connection Profiles ---

    pub fn list_profiles(&self) -> AppResult<Vec<ConnectionProfile>> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT payload_json FROM connection_profiles ORDER BY favourite DESC, name ASC",
            )
            .map_err(map_sql_err)?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(map_sql_err)?;
        let mut out = Vec::new();
        for item in rows {
            let json = item.map_err(map_sql_err)?;
            let profile: ConnectionProfile = serde_json::from_str(&json).map_err(map_serde_err)?;
            out.push(profile);
        }
        Ok(out)
    }

    pub fn get_profile(&self, id: Uuid) -> AppResult<Option<ConnectionProfile>> {
        let conn = self.lock()?;
        let json: Option<String> = conn
            .query_row(
                "SELECT payload_json FROM connection_profiles WHERE id = ?1",
                params![id.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sql_err)?;
        match json {
            Some(j) => Ok(Some(serde_json::from_str(&j).map_err(map_serde_err)?)),
            None => Ok(None),
        }
    }

    pub fn upsert_profile(&self, profile: &ConnectionProfile) -> AppResult<()> {
        profile.validate()?;
        let json = serde_json::to_string(profile).map_err(map_serde_err)?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO connection_profiles (id, name, folder, favourite, updated_at, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               folder = excluded.folder,
               favourite = excluded.favourite,
               updated_at = excluded.updated_at,
               payload_json = excluded.payload_json",
            params![
                profile.id.to_string(),
                profile.name,
                profile.folder,
                if profile.favourite { 1 } else { 0 },
                profile.updated_at.to_rfc3339(),
                json,
            ],
        )
        .map_err(map_sql_err)?;
        Ok(())
    }

    pub fn delete_profile(&self, id: Uuid) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "DELETE FROM connection_profiles WHERE id = ?1",
            params![id.to_string()],
        )
        .map_err(map_sql_err)?;
        Ok(())
    }

    // --- Cloud Accounts ---

    pub fn list_cloud_accounts(&self) -> AppResult<Vec<CloudAccount>> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM cloud_accounts ORDER BY display_name ASC")
            .map_err(map_sql_err)?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(map_sql_err)?;
        let mut out = Vec::new();
        for item in rows {
            let json = item.map_err(map_sql_err)?;
            out.push(serde_json::from_str(&json).map_err(map_serde_err)?);
        }
        Ok(out)
    }

    pub fn upsert_cloud_account(&self, account: &CloudAccount) -> AppResult<()> {
        let json = serde_json::to_string(account).map_err(map_serde_err)?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO cloud_accounts (id, provider, display_name, payload_json)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
               provider = excluded.provider,
               display_name = excluded.display_name,
               payload_json = excluded.payload_json",
            params![
                account.id.to_string(),
                format!("{:?}", account.provider),
                account.display_name,
                json,
            ],
        )
        .map_err(map_sql_err)?;
        Ok(())
    }

    pub fn delete_cloud_account(&self, id: Uuid) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "DELETE FROM cloud_accounts WHERE id = ?1",
            params![id.to_string()],
        )
        .map_err(map_sql_err)?;
        Ok(())
    }

    // --- Query History ---

    pub fn record_history(&self, entry: &QueryHistoryEntry) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO query_history (
                id, profile_id, profile_name, executed_at, duration_ms,
                status, rows_count, statement_hash, sql_text, favourite,
                source, access
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                entry.id.to_string(),
                entry.profile_id.to_string(),
                entry.profile_name,
                entry.executed_at.to_rfc3339(),
                entry.duration_ms as i64,
                serde_json::to_string(&entry.status).map_err(map_serde_err)?,
                entry.rows_affected_or_returned.map(|v| v as i64),
                entry.statement_hash,
                entry.sql_text,
                if entry.favourite { 1 } else { 0 },
                entry
                    .source
                    .map(|v| serde_json::to_string(&v))
                    .transpose()
                    .map_err(map_serde_err)?,
                entry
                    .access
                    .map(|v| serde_json::to_string(&v))
                    .transpose()
                    .map_err(map_serde_err)?,
            ],
        )
        .map_err(map_sql_err)?;
        Ok(())
    }

    pub fn list_history(
        &self,
        profile_id: Option<Uuid>,
        search: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<QueryHistoryEntry>> {
        let conn = self.lock()?;
        let mut sql = String::from(
            "SELECT id, profile_id, profile_name, executed_at, duration_ms,
                    status, rows_count, statement_hash, sql_text, favourite,
                    source, access
             FROM query_history WHERE 1=1",
        );
        let mut bound: Vec<String> = Vec::new();
        if let Some(pid) = profile_id {
            sql.push_str(" AND profile_id = ?");
            bound.push(pid.to_string());
        }
        if let Some(q) = search.filter(|s| !s.trim().is_empty()) {
            sql.push_str(" AND (COALESCE(sql_text, '') LIKE ? OR profile_name LIKE ?)");
            let pat = format!("%{}%", q.trim());
            bound.push(pat.clone());
            bound.push(pat);
        }
        sql.push_str(&format!(
            " ORDER BY executed_at DESC LIMIT {}",
            limit.clamp(1, 2000)
        ));

        let mut stmt = conn.prepare(&sql).map_err(map_sql_err)?;
        let params_refs: Vec<&dyn rusqlite::ToSql> =
            bound.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        let rows = stmt
            .query_map(params_refs.as_slice(), |row| {
                let id_str: String = row.get(0)?;
                let pid_str: String = row.get(1)?;
                let executed_str: String = row.get(3)?;
                let status_str: String = row.get(5)?;
                let rows_count: Option<i64> = row.get(6)?;
                Ok(QueryHistoryEntry {
                    id: Uuid::parse_str(&id_str).unwrap_or_else(|_| Uuid::new_v4()),
                    profile_id: Uuid::parse_str(&pid_str).unwrap_or_else(|_| Uuid::nil()),
                    profile_name: row.get(2)?,
                    executed_at: DateTime::parse_from_rfc3339(&executed_str)
                        .map(|d| d.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now()),
                    duration_ms: row.get::<_, i64>(4)?.max(0) as u64,
                    status: serde_json::from_str(&status_str).unwrap_or(QueryStatus::Completed),
                    rows_affected_or_returned: rows_count.map(|v| v.max(0) as u64),
                    statement_hash: row.get(7)?,
                    sql_text: row.get(8)?,
                    favourite: row.get::<_, i64>(9)? != 0,
                    // Unknown or unreadable values load as "not recorded" rather than a guess.
                    source: row
                        .get::<_, Option<String>>(10)?
                        .and_then(|s| serde_json::from_str(&s).ok()),
                    access: row
                        .get::<_, Option<String>>(11)?
                        .and_then(|s| serde_json::from_str(&s).ok()),
                })
            })
            .map_err(map_sql_err)?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(map_sql_err)?);
        }
        Ok(out)
    }

    pub fn prune_history(&self, retention_days: u32) -> AppResult<usize> {
        let cutoff = (Utc::now() - Duration::days(i64::from(retention_days))).to_rfc3339();
        let conn = self.lock()?;
        let deleted = conn
            .execute(
                "DELETE FROM query_history WHERE favourite = 0 AND executed_at < ?1",
                params![cutoff],
            )
            .map_err(map_sql_err)?;
        Ok(deleted)
    }

    pub fn purge_all_history(&self) -> AppResult<usize> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM query_history", [])
            .map_err(map_sql_err)
    }

    // --- Workspace Drafts ---

    pub fn save_draft(&self, tab: &WorkspaceTab) -> AppResult<()> {
        let json = serde_json::to_string(tab).map_err(map_serde_err)?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO workspace_drafts (id, profile_id, updated_at, payload_json)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
               updated_at = excluded.updated_at,
               payload_json = excluded.payload_json",
            params![
                tab.id.to_string(),
                tab.profile_id.to_string(),
                Utc::now().to_rfc3339(),
                json,
            ],
        )
        .map_err(map_sql_err)?;
        Ok(())
    }

    pub fn list_drafts(&self) -> AppResult<Vec<WorkspaceTab>> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM workspace_drafts ORDER BY updated_at DESC")
            .map_err(map_sql_err)?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(map_sql_err)?;
        let mut out = Vec::new();
        for item in rows {
            let json = item.map_err(map_sql_err)?;
            out.push(serde_json::from_str(&json).map_err(map_serde_err)?);
        }
        Ok(out)
    }

    pub fn purge_all_drafts(&self) -> AppResult<usize> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM workspace_drafts", [])
            .map_err(map_sql_err)
    }

    // --- Settings ---

    pub fn load_settings(&self) -> AppResult<AppSettings> {
        let conn = self.lock()?;
        let json: Option<String> = conn
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sql_err)?;
        match json {
            Some(j) => Ok(serde_json::from_str(&j).map_err(map_serde_err)?),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> AppResult<()> {
        let json = serde_json::to_string(settings).map_err(map_serde_err)?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO app_settings (key, value_json, updated_at)
             VALUES ('app_settings', ?1, ?2)
             ON CONFLICT(key) DO UPDATE SET
               value_json = excluded.value_json,
               updated_at = excluded.updated_at",
            params![json, Utc::now().to_rfc3339()],
        )
        .map_err(map_sql_err)?;
        Ok(())
    }

    // --- SSH Known Hosts (strict TOFU / fail-closed) ---

    pub fn get_known_host_fingerprint(&self, host_port: &str) -> AppResult<Option<String>> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT fingerprint FROM known_ssh_hosts WHERE host_port = ?1",
            params![host_port],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_sql_err)
    }

    pub fn trust_known_host_fingerprint(
        &self,
        host_port: &str,
        fingerprint: &str,
    ) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO known_ssh_hosts (host_port, fingerprint, trusted_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(host_port) DO UPDATE SET
               fingerprint = excluded.fingerprint,
               trusted_at = excluded.trusted_at",
            params![host_port, fingerprint, Utc::now().to_rfc3339()],
        )
        .map_err(map_sql_err)?;
        Ok(())
    }
}

fn run_migrations(conn: &mut Connection, db_path: &Path) -> AppResult<()> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at TEXT NOT NULL
        )",
        [],
    )
    .map_err(map_sql_err)?;

    let current: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .map_err(map_sql_err)?;

    if current >= CURRENT_SCHEMA_VERSION {
        return Ok(());
    }

    // Backup existing database before applying schema upgrades.
    if current > 0 && db_path.exists() {
        let backup = db_path.with_extension(format!("sqlite3.bak.v{current}"));
        let _ = std::fs::copy(db_path, backup);
    }

    let tx = conn.transaction().map_err(map_sql_err)?;
    if current < 1 {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS connection_profiles (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                folder TEXT,
                favourite INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS cloud_accounts (
                id TEXT PRIMARY KEY,
                provider TEXT NOT NULL,
                display_name TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS query_history (
                id TEXT PRIMARY KEY,
                profile_id TEXT NOT NULL,
                profile_name TEXT NOT NULL,
                executed_at TEXT NOT NULL,
                duration_ms INTEGER NOT NULL,
                status TEXT NOT NULL,
                rows_count INTEGER,
                statement_hash TEXT NOT NULL,
                sql_text TEXT,
                favourite INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_history_profile_time
                ON query_history(profile_id, executed_at DESC);
            CREATE TABLE IF NOT EXISTS workspace_drafts (
                id TEXT PRIMARY KEY,
                profile_id TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS known_ssh_hosts (
                host_port TEXT PRIMARY KEY,
                fingerprint TEXT NOT NULL,
                trusted_at TEXT NOT NULL
            );",
        )
        .map_err(map_sql_err)?;

        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            params![1i64, Utc::now().to_rfc3339()],
        )
        .map_err(map_sql_err)?;
    }
    if current < 2 {
        // Who ran each query and whether it read or wrote. Older rows keep NULL ("not recorded").
        tx.execute_batch(
            "ALTER TABLE query_history ADD COLUMN source TEXT;
             ALTER TABLE query_history ADD COLUMN access TEXT;",
        )
        .map_err(map_sql_err)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            params![2i64, Utc::now().to_rfc3339()],
        )
        .map_err(map_sql_err)?;
    }

    tx.commit().map_err(map_sql_err)?;
    Ok(())
}

fn map_sql_err(err: rusqlite::Error) -> AppError {
    AppError::local_storage(format!("Local SQLite storage error: {err}"))
}

fn map_serde_err(err: serde_json::Error) -> AppError {
    AppError::local_storage(format!("Local storage serialization error: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ds_domain::{EngineKind, Environment, QueryAccess, QuerySource, TabKind};
    use tempfile::TempDir;

    #[test]
    fn legacy_state_is_copied_with_a_wal_connection_open() {
        let base = TempDir::new().unwrap();
        let legacy = base.path().join(LEGACY_BUNDLE_IDS[0]);
        let repo = LocalRepository::open_at(legacy.join("state.sqlite3")).unwrap();
        let profile = ConnectionProfile::new_sqlite("local", "/tmp/a.sqlite3".into());
        repo.upsert_profile(&profile).unwrap();
        assert!(legacy.join("state.sqlite3-wal").exists());

        let outcome =
            migrate_legacy_dir(base.path(), DEFAULT_BUNDLE_ID, LEGACY_BUNDLE_IDS).unwrap();
        let current = base.path().join(DEFAULT_BUNDLE_ID);
        assert_eq!(
            outcome,
            LegacyMigration::Copied {
                from: legacy.clone(),
                to: current.clone()
            }
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&current).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                std::fs::metadata(current.join("state.sqlite3"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        let current_repo = LocalRepository::open_at(current.join("state.sqlite3")).unwrap();
        let profiles = current_repo.list_profiles().unwrap();
        let legacy_only = ConnectionProfile::new_sqlite("legacy only", "/tmp/b.sqlite3".into());
        repo.upsert_profile(&legacy_only).unwrap();
        assert_eq!(repo.list_profiles().unwrap().len(), 2);
        assert_eq!(current_repo.list_profiles().unwrap().len(), 1);
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].id, profile.id);

        // A second launch finds the current folder and leaves everything alone.
        assert_eq!(
            migrate_legacy_dir(base.path(), DEFAULT_BUNDLE_ID, LEGACY_BUNDLE_IDS).unwrap(),
            LegacyMigration::AlreadyPresent
        );
    }

    #[test]
    fn existing_current_folder_is_never_replaced_by_legacy_data() {
        let base = TempDir::new().unwrap();
        std::fs::create_dir_all(base.path().join(DEFAULT_BUNDLE_ID)).unwrap();
        std::fs::create_dir_all(base.path().join(LEGACY_BUNDLE_IDS[0])).unwrap();
        std::fs::write(base.path().join(LEGACY_BUNDLE_IDS[0]).join("marker"), "old").unwrap();

        assert_eq!(
            migrate_legacy_dir(base.path(), DEFAULT_BUNDLE_ID, LEGACY_BUNDLE_IDS).unwrap(),
            LegacyMigration::AlreadyPresent
        );
        assert!(
            base.path()
                .join(LEGACY_BUNDLE_IDS[0])
                .join("marker")
                .exists()
        );
        assert!(!base.path().join(DEFAULT_BUNDLE_ID).join("marker").exists());
    }

    #[test]
    fn missing_or_linked_legacy_folders_are_not_migrated() {
        let base = TempDir::new().unwrap();
        assert_eq!(
            migrate_legacy_dir(base.path(), DEFAULT_BUNDLE_ID, LEGACY_BUNDLE_IDS).unwrap(),
            LegacyMigration::NothingToMigrate
        );

        #[cfg(unix)]
        {
            let elsewhere = TempDir::new().unwrap();
            std::os::unix::fs::symlink(elsewhere.path(), base.path().join(LEGACY_BUNDLE_IDS[0]))
                .unwrap();
            assert_eq!(
                migrate_legacy_dir(base.path(), DEFAULT_BUNDLE_ID, LEGACY_BUNDLE_IDS).unwrap(),
                LegacyMigration::NothingToMigrate
            );
            assert!(!base.path().join(DEFAULT_BUNDLE_ID).exists());
        }
    }

    #[test]
    fn roundtrips_profiles_history_drafts_settings_and_known_hosts() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("state.sqlite3");
        let repo = LocalRepository::open_at(path.clone()).unwrap();

        let p = ConnectionProfile::new_network(
            "Prod Analytics",
            EngineKind::Postgres,
            "pg.prod.internal",
            5432,
            "analytics",
            "readonly_user",
            Environment::Production,
        );
        assert!(p.readonly);
        assert!(!p.history_save_sql);

        repo.upsert_profile(&p).unwrap();
        let loaded = repo.list_profiles().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "Prod Analytics");

        // Ensure no secret material ever lands in SQLite raw file
        let raw_bytes = std::fs::read(&path).unwrap();
        let raw_lossy = String::from_utf8_lossy(&raw_bytes);
        assert!(!raw_lossy.contains("password_plaintext"));

        // History recording & purge
        let h = QueryHistoryEntry {
            id: Uuid::new_v4(),
            profile_id: p.id,
            profile_name: p.name.clone(),
            executed_at: Utc::now(),
            duration_ms: 42,
            status: QueryStatus::Completed,
            rows_affected_or_returned: Some(10),
            statement_hash: "abc123".to_string(),
            sql_text: None, // prod policy
            favourite: false,
            source: Some(QuerySource::Agent(ds_domain::AgentKind::ClaudeCode)),
            access: Some(QueryAccess::Read),
        };
        repo.record_history(&h).unwrap();
        let listed = repo.list_history(Some(p.id), None, 50).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].source, h.source);
        assert_eq!(listed[0].access, Some(QueryAccess::Read));
        assert_eq!(repo.purge_all_history().unwrap(), 1);

        // Drafts & purge
        let tab = WorkspaceTab {
            id: Uuid::new_v4(),
            profile_id: p.id,
            title: "Query 1".to_string(),
            kind: TabKind::Sql,
            namespace: None,
            object_name: None,
            sql_draft: "SELECT 1;".to_string(),
            dirty: true,
        };
        repo.save_draft(&tab).unwrap();
        assert_eq!(repo.list_drafts().unwrap().len(), 1);
        assert_eq!(repo.purge_all_drafts().unwrap(), 1);

        // Settings
        let mut settings = repo.load_settings().unwrap();
        settings.default_page_size = 500;
        repo.save_settings(&settings).unwrap();
        assert_eq!(repo.load_settings().unwrap().default_page_size, 500);

        // Known SSH host
        repo.trust_known_host_fingerprint("bastion.internal:22", "SHA256:xyz")
            .unwrap();
        assert_eq!(
            repo.get_known_host_fingerprint("bastion.internal:22")
                .unwrap()
                .as_deref(),
            Some("SHA256:xyz")
        );
    }
    #[test]
    fn legacy_settings_without_ai_section_load_with_defaults() {
        let dir = TempDir::new().unwrap();
        let repo = LocalRepository::open_at(dir.path().join("state.sqlite3")).unwrap();

        // Settings JSON exactly as persisted before the AI agent integration existed.
        let legacy = r#"{"theme":"light","density":"compact","reduced_motion":true,
            "default_page_size":200,"preview_row_cap":10000,"preview_byte_cap_mb":32,
            "max_connections_per_profile":4,"max_active_profiles":20,
            "history_retention_days":30,"persist_sql_drafts":true,
            "safe_csv_formula_guard":true,"strict_prod_readonly":true}"#;
        repo.lock()
            .unwrap()
            .execute(
                "INSERT INTO app_settings (key, value_json, updated_at)
                 VALUES ('app_settings', ?1, ?2)",
                params![legacy, Utc::now().to_rfc3339()],
            )
            .unwrap();

        let loaded = repo.load_settings().unwrap();
        assert_eq!(loaded.default_page_size, 200);
        assert!(loaded.reduced_motion);
        assert_eq!(loaded.ai, ds_domain::AiSettings::default());

        // Round-trip with a customised AI section.
        let mut updated = loaded;
        updated.ai.default_agent = Some(ds_domain::AgentKind::GeminiCli);
        updated.ai.default_mode = ds_domain::AgentMode::Act;
        updated.ai.share_result_rows = true;
        updated.ai.timeout_secs = 90;
        repo.save_settings(&updated).unwrap();
        assert_eq!(repo.load_settings().unwrap().ai, updated.ai);
    }

    #[test]
    fn v1_history_rows_load_after_migration_without_source_or_access() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("state.sqlite3");
        {
            // A database exactly as schema version 1 left it, with one recorded query.
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
                 INSERT INTO schema_migrations VALUES (1, '2026-11-01T00:00:00Z');
                 CREATE TABLE query_history (
                    id TEXT PRIMARY KEY, profile_id TEXT NOT NULL, profile_name TEXT NOT NULL,
                    executed_at TEXT NOT NULL, duration_ms INTEGER NOT NULL, status TEXT NOT NULL,
                    rows_count INTEGER, statement_hash TEXT NOT NULL, sql_text TEXT,
                    favourite INTEGER NOT NULL DEFAULT 0);
                 INSERT INTO query_history VALUES (
                    '00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000002',
                    'orders-db', '2026-11-27T14:05:00+00:00', 42, '\"completed\"', 7, 'abc',
                    'SELECT 1', 0);",
            )
            .unwrap();
        }
        let repo = LocalRepository::open_at(path.clone()).unwrap();
        let rows = repo.list_history(None, None, 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].sql_text.as_deref(), Some("SELECT 1"));
        assert_eq!(rows[0].source, None);
        assert_eq!(rows[0].access, None);
        assert!(path.with_extension("sqlite3.bak.v1").exists());
    }
}
