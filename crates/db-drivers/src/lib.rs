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

/// Serialises a session-level statement timeout `SET` with the statement it governs.
///
/// The timeout is a session setting, so two statements started concurrently on one session
/// could otherwise interleave as `SET 300`, `SET 30`, statement 1, statement 2 and stop the
/// first statement at 30 s. A driver holds the guard from the `SET` until its statement has
/// been sent (the server then runs it before anything sent later), and releases it before
/// rows stream, so a long result never blocks the next statement from starting.
///
/// A transaction-pooling proxy such as PgBouncer can still apply the session setting to
/// another client's statement or lose it between statements; the engine's own timeout and
/// cancel remain the outer bound there.
pub(crate) struct StatementTimeoutGate {
    /// Value last set outside a transaction, in seconds (0 = unknown).
    last_secs: tokio::sync::Mutex<u64>,
}

impl StatementTimeoutGate {
    pub(crate) fn new() -> Self {
        Self {
            last_secs: tokio::sync::Mutex::new(0),
        }
    }

    /// Waits for the session, then runs `set` unless `secs` is already in effect. Outside a
    /// transaction the value persists, so it is only sent when it changes; inside one it is
    /// sent every time, because a rollback restores the previous value. `set` returns false
    /// on failure, which forgets the cached value. Hold the returned guard until the
    /// statement has been sent.
    pub(crate) async fn enter<F, Fut>(
        &self,
        secs: u64,
        in_transaction: bool,
        set: F,
    ) -> tokio::sync::MutexGuard<'_, u64>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = bool>,
    {
        let mut last = self.last_secs.lock().await;
        if in_transaction || *last != secs {
            let applied = set().await;
            *last = if applied && !in_transaction { secs } else { 0 };
        }
        last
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

    /// Simulates a server that applies session settings and statements in the order they
    /// are sent: every statement must start under the timeout its own caller set, however
    /// the callers interleave, and rows stream after the gate is released.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn timeout_set_and_statement_start_never_interleave() {
        use std::sync::Mutex as StdMutex;

        #[derive(Debug, Clone, Copy, PartialEq)]
        enum Sent {
            Set(u64),
            Statement(u64),
            Rows(u64),
        }

        let gate = Arc::new(StatementTimeoutGate::new());
        let wire = Arc::new(StdMutex::new(Vec::new()));
        let mut tasks = Vec::new();
        for i in 0..64u64 {
            let gate = gate.clone();
            let wire = wire.clone();
            let secs = if i % 2 == 0 { 300 } else { 30 };
            tasks.push(tokio::spawn(async move {
                let w = &wire;
                let guard = gate
                    .enter(secs, false, move || async move {
                        w.lock().unwrap().push(Sent::Set(secs));
                        tokio::task::yield_now().await;
                        true
                    })
                    .await;
                // Prepare and send while holding the gate.
                tokio::task::yield_now().await;
                wire.lock().unwrap().push(Sent::Statement(secs));
                drop(guard);
                // Rows stream without the gate.
                tokio::task::yield_now().await;
                wire.lock().unwrap().push(Sent::Rows(secs));
            }));
        }
        for t in tasks {
            t.await.unwrap();
        }

        let wire = wire.lock().unwrap();
        let mut in_effect = 0;
        let mut statements = 0;
        for sent in wire.iter() {
            match *sent {
                Sent::Set(secs) => in_effect = secs,
                Sent::Statement(secs) => {
                    assert_eq!(in_effect, secs, "statement ran under another timeout");
                    statements += 1;
                }
                Sent::Rows(_) => {}
            }
        }
        assert_eq!(statements, 64);
    }

    #[tokio::test]
    async fn timeout_is_resent_in_transactions_and_after_failures() {
        let gate = StatementTimeoutGate::new();
        let sets = std::sync::atomic::AtomicUsize::new(0);
        let counter = &sets;
        let count = move || async move {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            true
        };
        drop(gate.enter(30, false, count).await);
        drop(gate.enter(30, false, count).await);
        assert_eq!(sets.load(std::sync::atomic::Ordering::SeqCst), 1);
        // Inside a transaction a rollback may restore the old value, so always resend.
        drop(gate.enter(30, true, count).await);
        drop(gate.enter(30, false, count).await);
        assert_eq!(sets.load(std::sync::atomic::Ordering::SeqCst), 3);
        // A failed SET is forgotten and retried.
        drop(gate.enter(10, false, || async { false }).await);
        drop(gate.enter(10, false, count).await);
        assert_eq!(sets.load(std::sync::atomic::Ordering::SeqCst), 4);
    }
}
