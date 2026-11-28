//! Concrete database drivers for P0 engines: SQLite (bundled), PostgreSQL, and MySQL / MariaDB.

pub mod mysql;
pub mod postgres;
pub mod sqlite;

use ds_domain::{AppError, AppResult, DatabaseDriver, EngineKind};
use std::collections::HashMap;
use std::sync::Arc;

pub use mysql::MysqlDriver;
pub use postgres::PostgresDriver;
pub use sqlite::SqliteDriver;

/// Bounds every statement on the server as well as in the engine: the engine stops waiting
/// after `timeout_secs` and cancels, and the server stops the statement on its own even when
/// the cancel cannot reach it (a dropped tunnel, a closed app). Clamped like the engine's
/// own timeout. `None` for SQLite, which runs in process and is interrupted directly.
pub(crate) fn statement_timeout_sql(engine: EngineKind, timeout_secs: u64) -> Option<String> {
    let secs = timeout_secs.clamp(5, 3600);
    match engine {
        EngineKind::Postgres => Some(format!("SET statement_timeout = {}", secs * 1000)),
        // MySQL limits read-only SELECTs; MariaDB limits every statement, in seconds.
        EngineKind::Mysql => Some(format!("SET SESSION max_execution_time = {}", secs * 1000)),
        EngineKind::MariaDb => Some(format!("SET SESSION max_statement_time = {secs}")),
        EngineKind::Sqlite => None,
    }
}

pub struct DriverRegistry {
    drivers: HashMap<EngineKind, Arc<dyn DatabaseDriver>>,
}

impl DriverRegistry {
    pub fn with_p0_drivers() -> Self {
        let mut drivers: HashMap<EngineKind, Arc<dyn DatabaseDriver>> = HashMap::new();
        drivers.insert(EngineKind::Sqlite, Arc::new(SqliteDriver));
        drivers.insert(EngineKind::Postgres, Arc::new(PostgresDriver));
        drivers.insert(
            EngineKind::Mysql,
            Arc::new(MysqlDriver::new(EngineKind::Mysql)),
        );
        drivers.insert(
            EngineKind::MariaDb,
            Arc::new(MysqlDriver::new(EngineKind::MariaDb)),
        );
        Self { drivers }
    }

    pub fn get(&self, engine: EngineKind) -> AppResult<Arc<dyn DatabaseDriver>> {
        self.drivers.get(&engine).cloned().ok_or_else(|| {
            AppError::unsupported(format!(
                "Database driver for {} is not registered",
                engine.display_name()
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statement_timeouts_per_engine() {
        assert_eq!(
            statement_timeout_sql(EngineKind::Postgres, 10).as_deref(),
            Some("SET statement_timeout = 10000")
        );
        assert_eq!(
            statement_timeout_sql(EngineKind::Mysql, 1).as_deref(),
            Some("SET SESSION max_execution_time = 5000")
        );
        assert_eq!(
            statement_timeout_sql(EngineKind::MariaDb, 9000).as_deref(),
            Some("SET SESSION max_statement_time = 3600")
        );
        assert_eq!(statement_timeout_sql(EngineKind::Sqlite, 10), None);
    }
}
