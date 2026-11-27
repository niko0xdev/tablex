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
