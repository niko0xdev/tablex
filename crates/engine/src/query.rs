//! Query execution engine: dialect-aware statement boundaries, bounded streaming,
//! cancellation, EXPLAIN safety, and policy-aware query history recording.

use chrono::Utc;
use ds_db_core::{split_statements, statement_at_cursor, statement_hash};
use ds_domain::{
    AppError, AppResult, ColumnMeta, ConnectionProfile, DatabaseSession, ErrorCategory,
    ExecuteOptions, QueryAccess, QueryEvent, QueryHistoryEntry, QueryMetrics, QueryStatus, Row,
    TypedValue,
};
use ds_local_storage::LocalRepository;
use std::sync::Arc;
use tokio::sync::mpsc;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct QueryResultSet {
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<Row>,
    pub affected_rows: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct QueryExecutionResult {
    pub job_id: Uuid,
    pub status: QueryStatus,
    pub result_sets: Vec<QueryResultSet>,
    pub metrics: QueryMetrics,
    pub error: Option<AppError>,
}

pub struct QueryService {
    repo: Arc<LocalRepository>,
}

/// Read when every statement only reads; otherwise Write. Uses the same conservative
/// classifier as agent plan steps, so anything it cannot prove read-only counts as a write.
pub fn classify_statements(statements: &[String]) -> QueryAccess {
    let any_write = statements
        .iter()
        .any(|s| ds_agent::classify_sql_access(s) == ds_agent::StepAccess::Write);
    if any_write || statements.is_empty() {
        QueryAccess::Write
    } else {
        QueryAccess::Read
    }
}

/// Stops a running [`QueryService::execute_read`]. Clones share one signal, so a caller can
/// keep one and hand another to the task running the reads.
#[derive(Debug, Clone)]
pub struct ReadCancel {
    signal: Arc<tokio::sync::watch::Sender<bool>>,
}

impl Default for ReadCancel {
    fn default() -> Self {
        Self::new()
    }
}

impl ReadCancel {
    pub fn new() -> Self {
        Self {
            signal: Arc::new(tokio::sync::watch::channel(false).0),
        }
    }

    pub fn cancel(&self) {
        self.signal.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.signal.borrow()
    }

    async fn cancelled(&self) {
        let mut rx = self.signal.subscribe();
        let _ = rx.wait_for(|c| *c).await;
    }
}

async fn wait_for_cancel(cancel: Option<&ReadCancel>) {
    match cancel {
        Some(c) => c.cancelled().await,
        None => std::future::pending().await,
    }
}

fn cancelled_read_error() -> AppError {
    AppError::cancelled("The read was cancelled before it finished; its rows are not shown.")
}

/// How one statement ended.
enum RunOutcome {
    Done(QueryMetrics),
    Failed(AppError),
    /// The engine's timeout elapsed; the active query has been asked to cancel.
    TimedOut,
}

/// One statement's streamed result and how it ended.
struct StatementRun {
    columns: Vec<ColumnMeta>,
    rows: Vec<Row>,
    affected: Option<u64>,
    /// Status reported by the stream's own events (cancelled or failed mid-stream).
    event_status: QueryStatus,
    event_error: Option<AppError>,
    notices: Vec<String>,
    outcome: RunOutcome,
    /// The caller's [`ReadCancel`] fired; rows after that point were not collected.
    cancel_requested: bool,
}

fn empty_metrics() -> QueryMetrics {
    QueryMetrics {
        elapsed_ms: 0,
        rows_received: 0,
        affected_rows: None,
        preview_capped: false,
        warnings: Vec::new(),
    }
}

fn timeout_error(timeout_secs: u64) -> AppError {
    AppError::new(
        ErrorCategory::Timeout,
        format!("Query exceeded timeout of {timeout_secs}s"),
    )
}

/// Streams one statement with the engine timeout (clamped to 5 s – 1 h), cancelling the
/// active query when it elapses. `Err` only when the worker task itself failed.
///
/// When `cancel` fires, collection stops at once. The server is asked to stop the statement
/// only after it has reported its columns, so the request cannot reach a statement queued
/// ahead of it on the shared session (an editor query, say); before that the read is
/// abandoned and still ends at its row limit and server-side timeout.
async fn run_statement(
    session: &Arc<dyn DatabaseSession>,
    sql: &str,
    params: &[TypedValue],
    opts: ExecuteOptions,
    cancel: Option<&ReadCancel>,
) -> AppResult<StatementRun> {
    let (tx, mut rx) = mpsc::channel(4);
    let sess = session.clone();
    let sql_owned = sql.to_string();
    let params_owned = params.to_vec();
    let timeout = std::time::Duration::from_secs(opts.timeout_secs.clamp(5, 3600));
    let exec_handle = tokio::spawn(async move {
        tokio::time::timeout(
            timeout,
            sess.execute_stream(&sql_owned, &params_owned, opts, tx),
        )
        .await
    });

    let mut run = StatementRun {
        columns: Vec::new(),
        rows: Vec::new(),
        affected: None,
        event_status: QueryStatus::Completed,
        event_error: None,
        notices: Vec::new(),
        outcome: RunOutcome::TimedOut,
        cancel_requested: false,
    };
    let mut reached_server = false;
    loop {
        let ev = tokio::select! {
            ev = rx.recv() => ev,
            () = wait_for_cancel(cancel) => {
                run.cancel_requested = true;
                if reached_server && !exec_handle.is_finished() {
                    let _ = session.cancel_active().await;
                }
                // Dropping the receiver stops the driver streaming further rows.
                drop(rx);
                break;
            }
        };
        let Some(ev) = ev else { break };
        match ev {
            QueryEvent::Columns { columns, .. } => {
                reached_server = true;
                run.columns = columns;
            }
            QueryEvent::Batch { batch, .. } => {
                reached_server = true;
                run.rows.extend(batch.rows);
            }
            QueryEvent::Notice { message, .. } => run.notices.push(message),
            QueryEvent::ResultEnd { affected_rows, .. } => run.affected = affected_rows,
            QueryEvent::Cancelled { .. } => run.event_status = QueryStatus::Cancelled,
            QueryEvent::Failed { error, .. } | QueryEvent::ConnectionLost { error, .. } => {
                run.event_status = QueryStatus::Failed;
                run.event_error = Some(error);
            }
            QueryEvent::Started { .. } | QueryEvent::Completed { .. } => {}
        }
    }

    let joined = exec_handle.await.map_err(|e| {
        AppError::new(
            ErrorCategory::DbError,
            format!("Query worker panicked: {e}"),
        )
    })?;
    run.outcome = match joined {
        Ok(Ok(metrics)) => RunOutcome::Done(metrics),
        Ok(Err(err)) => RunOutcome::Failed(err),
        Err(_) => {
            let _ = session.cancel_active().await;
            RunOutcome::TimedOut
        }
    };
    Ok(run)
}

impl QueryService {
    pub fn new(repo: Arc<LocalRepository>) -> Self {
        Self { repo }
    }

    /// Runs either the single statement under cursor or all statements in the SQL buffer.
    #[allow(clippy::too_many_arguments)]
    pub async fn execute_sql(
        &self,
        profile: &ConnectionProfile,
        session: &Arc<dyn DatabaseSession>,
        generation: u64,
        sql_buffer: &str,
        cursor_offset: Option<usize>,
        run_all: bool,
        options: ExecuteOptions,
    ) -> AppResult<QueryExecutionResult> {
        let statements: Vec<String> = if run_all {
            split_statements(profile.engine, sql_buffer)
                .into_iter()
                .map(|s| s.text)
                .collect()
        } else if let Some(offset) = cursor_offset {
            statement_at_cursor(profile.engine, sql_buffer, offset)
                .map(|s| vec![s.text])
                .unwrap_or_default()
        } else {
            let trimmed = sql_buffer.trim();
            if trimmed.is_empty() {
                Vec::new()
            } else {
                vec![trimmed.to_string()]
            }
        };

        if statements.is_empty() {
            return Err(AppError::new(
                ErrorCategory::Unsupported,
                "No SQL statement to execute",
            ));
        }

        let mut all_sets = Vec::new();
        let mut total_elapsed_ms = 0u64;
        let mut total_rows = 0usize;
        let mut last_affected = None;
        let mut preview_capped = false;
        let mut warnings = Vec::new();
        let mut final_status = QueryStatus::Completed;
        let mut final_err = None;

        for stmt_sql in &statements {
            let mut stmt_opts = options.clone();
            stmt_opts.job_id = Uuid::new_v4();
            stmt_opts.generation = generation;
            let run = run_statement(session, stmt_sql, &[], stmt_opts, None).await?;
            warnings.extend(run.notices);
            if let Some(err) = run.event_error {
                final_err = Some(err);
            }
            match run.outcome {
                RunOutcome::Done(metrics) => {
                    let mut stmt_status = run.event_status;
                    total_elapsed_ms += metrics.elapsed_ms;
                    total_rows += metrics.rows_received;
                    last_affected = metrics.affected_rows.or(run.affected);
                    preview_capped |= metrics.preview_capped;
                    warnings.extend(metrics.warnings);
                    if metrics.preview_capped {
                        stmt_status = QueryStatus::PartialCapReached;
                    }
                    all_sets.push(QueryResultSet {
                        columns: run.columns,
                        rows: run.rows,
                        affected_rows: last_affected,
                    });
                    final_status = stmt_status;
                }
                RunOutcome::Failed(err) => {
                    final_status = if err.category == ErrorCategory::Cancelled {
                        QueryStatus::Cancelled
                    } else {
                        QueryStatus::Failed
                    };
                    if !run.columns.is_empty() || !run.rows.is_empty() {
                        all_sets.push(QueryResultSet {
                            columns: run.columns,
                            rows: run.rows,
                            affected_rows: None,
                        });
                    }
                    final_err = Some(err);
                    break;
                }
                RunOutcome::TimedOut => {
                    final_status = QueryStatus::Failed;
                    final_err = Some(timeout_error(options.timeout_secs));
                    break;
                }
            }
        }

        // Record query history honoring per-profile privacy policy (Production omits SQL text by default)
        self.record(
            profile,
            &statements,
            final_status,
            total_elapsed_ms,
            last_affected.or(Some(total_rows as u64)),
            options.source,
        );

        Ok(QueryExecutionResult {
            job_id: options.job_id,
            status: final_status,
            result_sets: all_sets,
            metrics: QueryMetrics {
                elapsed_ms: total_elapsed_ms,
                rows_received: total_rows,
                affected_rows: last_affected,
                preview_capped,
                warnings,
            },
            error: final_err,
        })
    }

    /// Runs one read-only, parameterised statement, as Record trace plans them. Refuses
    /// anything that is not a single statement the conservative classifier proves read-only;
    /// the session's own read-only enforcement still applies on top. Recorded in Activity
    /// under `options.source`, honouring the profile's SQL text policy.
    ///
    /// A read stopped by `cancel`, by the server, or by a cancel event ends as
    /// [`QueryStatus::Cancelled`] with an error and no rows, never as a loaded result.
    #[allow(clippy::too_many_arguments)]
    pub async fn execute_read(
        &self,
        profile: &ConnectionProfile,
        session: &Arc<dyn DatabaseSession>,
        generation: u64,
        sql: &str,
        params: &[TypedValue],
        options: ExecuteOptions,
        cancel: Option<&ReadCancel>,
    ) -> AppResult<QueryExecutionResult> {
        let statements: Vec<String> = split_statements(profile.engine, sql)
            .into_iter()
            .map(|s| s.text)
            .collect();
        if statements.len() != 1 || classify_statements(&statements) != QueryAccess::Read {
            return Err(AppError::permission_denied(
                "Only a single read-only statement can run here.",
            ));
        }
        if cancel.is_some_and(ReadCancel::is_cancelled) {
            return Ok(QueryExecutionResult {
                job_id: options.job_id,
                status: QueryStatus::Cancelled,
                result_sets: Vec::new(),
                metrics: empty_metrics(),
                error: Some(cancelled_read_error()),
            });
        }
        let mut stmt_opts = options.clone();
        stmt_opts.job_id = Uuid::new_v4();
        stmt_opts.generation = generation;
        let run = run_statement(session, &statements[0], params, stmt_opts, cancel).await?;
        let mut warnings = run.notices;
        let cancelled = run.cancel_requested || run.event_status == QueryStatus::Cancelled;
        let (status, metrics, error, result_sets) = match run.outcome {
            RunOutcome::Done(metrics) if cancelled => (
                QueryStatus::Cancelled,
                Some(metrics),
                Some(cancelled_read_error()),
                Vec::new(),
            ),
            RunOutcome::Done(metrics) => {
                let status = if metrics.preview_capped {
                    QueryStatus::PartialCapReached
                } else {
                    run.event_status
                };
                warnings.extend(metrics.warnings.iter().cloned());
                let sets = vec![QueryResultSet {
                    columns: run.columns,
                    rows: run.rows,
                    affected_rows: None,
                }];
                (status, Some(metrics), run.event_error, sets)
            }
            RunOutcome::Failed(err) if cancelled || err.category == ErrorCategory::Cancelled => {
                (QueryStatus::Cancelled, None, Some(err), Vec::new())
            }
            RunOutcome::Failed(err) => (QueryStatus::Failed, None, Some(err), Vec::new()),
            RunOutcome::TimedOut if run.cancel_requested => (
                QueryStatus::Cancelled,
                None,
                Some(cancelled_read_error()),
                Vec::new(),
            ),
            RunOutcome::TimedOut => (
                QueryStatus::Failed,
                None,
                Some(timeout_error(options.timeout_secs)),
                Vec::new(),
            ),
        };
        let metrics = metrics.unwrap_or_else(empty_metrics);
        self.record(
            profile,
            &statements,
            status,
            metrics.elapsed_ms,
            Some(metrics.rows_received as u64),
            options.source,
        );
        Ok(QueryExecutionResult {
            job_id: options.job_id,
            status,
            result_sets,
            metrics: QueryMetrics {
                warnings,
                ..metrics
            },
            error,
        })
    }

    fn record(
        &self,
        profile: &ConnectionProfile,
        statements: &[String],
        status: QueryStatus,
        duration_ms: u64,
        rows: Option<u64>,
        source: Option<ds_domain::QuerySource>,
    ) {
        let joined_sql = statements.join(";\n");
        let entry = QueryHistoryEntry {
            id: Uuid::new_v4(),
            profile_id: profile.id,
            profile_name: profile.name.clone(),
            executed_at: Utc::now(),
            duration_ms,
            status,
            rows_affected_or_returned: rows,
            statement_hash: statement_hash(&joined_sql),
            sql_text: if profile.history_save_sql {
                Some(joined_sql)
            } else {
                None
            },
            favourite: false,
            source,
            access: Some(classify_statements(statements)),
        };
        let _ = self.repo.record_history(&entry);
    }

    /// Generates an EXPLAIN query safely (blocks EXPLAIN ANALYZE on Production profiles).
    pub fn build_explain_sql(
        profile: &ConnectionProfile,
        sql: &str,
        analyze: bool,
    ) -> AppResult<String> {
        if analyze && profile.environment.is_production() {
            return Err(AppError::permission_denied(
                "EXPLAIN ANALYZE is disabled on Production profiles because it executes the underlying statement.",
            ));
        }
        let prefix = match profile.engine {
            ds_domain::EngineKind::Sqlite => "EXPLAIN QUERY PLAN",
            ds_domain::EngineKind::Postgres => {
                if analyze {
                    "EXPLAIN ANALYZE"
                } else {
                    "EXPLAIN"
                }
            }
            ds_domain::EngineKind::Mysql | ds_domain::EngineKind::MariaDb => {
                if analyze {
                    "EXPLAIN ANALYZE"
                } else {
                    "EXPLAIN"
                }
            }
        };
        Ok(format!("{prefix} {sql}"))
    }
}

#[cfg(test)]
mod tests {
    use super::classify_statements;
    use ds_domain::QueryAccess;

    fn stmts(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn history_access_is_read_only_when_every_statement_reads() {
        assert_eq!(
            classify_statements(&stmts(&["SELECT 1", "SELECT count(*) FROM orders"])),
            QueryAccess::Read
        );
        assert_eq!(
            classify_statements(&stmts(&["SELECT 1", "UPDATE orders SET total = 0"])),
            QueryAccess::Write
        );
        assert_eq!(
            classify_statements(&stmts(&["ALTER TABLE orders ADD COLUMN note text"])),
            QueryAccess::Write
        );
        assert_eq!(classify_statements(&[]), QueryAccess::Write);
    }
}

#[cfg(test)]
mod read_tests {
    use super::*;
    use async_trait::async_trait;
    use ds_domain::{
        EngineCapabilities, EngineKind, NamespaceMeta, ReadOnlyEnforcement, ResultBatch,
        SchemaObject, TableMeta, TransactionState,
    };
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;

    #[derive(Clone, Copy, PartialEq)]
    enum Mode {
        /// Sends one row and completes.
        Rows,
        /// Reports a cancel event but still returns `Ok`, as drivers do.
        CancelEvent,
        /// Reports its columns, then waits for `cancel_active`.
        Hang,
    }

    struct MockSession {
        mode: Mode,
        executed: Mutex<Vec<String>>,
        cancels: AtomicUsize,
        released: Notify,
    }

    impl MockSession {
        fn new(mode: Mode) -> Arc<Self> {
            Arc::new(Self {
                mode,
                executed: Mutex::new(Vec::new()),
                cancels: AtomicUsize::new(0),
                released: Notify::new(),
            })
        }
    }

    fn metrics(rows: usize) -> QueryMetrics {
        QueryMetrics {
            rows_received: rows,
            ..empty_metrics()
        }
    }

    #[async_trait]
    impl DatabaseSession for MockSession {
        fn engine(&self) -> EngineKind {
            EngineKind::Sqlite
        }
        fn capabilities(&self) -> EngineCapabilities {
            ds_db_drivers::SqliteDriver::capabilities_static()
        }
        fn readonly_enforcement(&self) -> ReadOnlyEnforcement {
            ReadOnlyEnforcement::ReadWrite
        }
        fn transaction_state(&self) -> TransactionState {
            TransactionState::Idle
        }
        async fn ping(&self) -> AppResult<()> {
            Ok(())
        }
        async fn execute_stream(
            &self,
            sql: &str,
            _params: &[TypedValue],
            options: ExecuteOptions,
            tx: mpsc::Sender<QueryEvent>,
        ) -> AppResult<QueryMetrics> {
            self.executed.lock().unwrap().push(sql.to_string());
            let (job_id, generation) = (options.job_id, options.generation);
            let _ = tx
                .send(QueryEvent::Columns {
                    job_id,
                    generation,
                    sequence: 1,
                    result_set_id: 0,
                    columns: vec![ColumnMeta {
                        name: "id".into(),
                        type_name: "INTEGER".into(),
                        nullable: None,
                    }],
                })
                .await;
            if self.mode == Mode::Hang {
                self.released.notified().await;
            }
            let _ = tx
                .send(QueryEvent::Batch {
                    generation,
                    batch: ResultBatch {
                        job_id,
                        result_set_id: 0,
                        sequence: 2,
                        rows: vec![Row {
                            cells: vec![TypedValue::Int(7)],
                        }],
                        byte_count: 8,
                    },
                })
                .await;
            if self.mode != Mode::Rows {
                let _ = tx
                    .send(QueryEvent::Cancelled {
                        job_id,
                        generation,
                        sequence: 3,
                        metrics: metrics(1),
                    })
                    .await;
            }
            Ok(metrics(1))
        }
        async fn execute_dml(&self, _sql: &str, _params: &[TypedValue]) -> AppResult<u64> {
            unreachable!("reads never run DML")
        }
        async fn cancel_active(&self) -> AppResult<()> {
            self.cancels.fetch_add(1, Ordering::SeqCst);
            self.released.notify_one();
            Ok(())
        }
        async fn begin_transaction(&self, _read_only: bool) -> AppResult<()> {
            Ok(())
        }
        async fn commit_transaction(&self) -> AppResult<()> {
            Ok(())
        }
        async fn rollback_transaction(&self) -> AppResult<()> {
            Ok(())
        }
        async fn list_namespaces(&self) -> AppResult<Vec<NamespaceMeta>> {
            Ok(Vec::new())
        }
        async fn list_objects(&self, _namespace: &str) -> AppResult<Vec<SchemaObject>> {
            Ok(Vec::new())
        }
        async fn describe_table(&self, _namespace: &str, _table: &str) -> AppResult<TableMeta> {
            Err(AppError::new(ErrorCategory::Unsupported, "not described"))
        }
        async fn close(&self) -> AppResult<()> {
            Ok(())
        }
    }

    fn fixture() -> (tempfile::TempDir, QueryService, ConnectionProfile) {
        let dir = tempfile::tempdir().unwrap();
        let repo = LocalRepository::open_at(dir.path().join("state.sqlite")).unwrap();
        let profile = ConnectionProfile::new_sqlite("Trace", dir.path().join("db.sqlite"));
        (dir, QueryService::new(Arc::new(repo)), profile)
    }

    async fn read(
        mode: Mode,
        sql: &str,
        cancel: Option<&ReadCancel>,
    ) -> (Arc<MockSession>, AppResult<QueryExecutionResult>) {
        let (_dir, service, profile) = fixture();
        let mock = MockSession::new(mode);
        let session: Arc<dyn DatabaseSession> = mock.clone();
        let res = service
            .execute_read(
                &profile,
                &session,
                1,
                sql,
                &[TypedValue::Int(7)],
                ExecuteOptions::default(),
                cancel,
            )
            .await;
        (mock, res)
    }

    #[tokio::test]
    async fn refuses_multiple_statements_and_writes_without_running_them() {
        for sql in [
            "SELECT * FROM t WHERE id = ?; SELECT 1",
            "DELETE FROM t WHERE id = ?",
            "UPDATE t SET name = 'x' WHERE id = ?",
            "DROP TABLE t",
        ] {
            let (mock, res) = read(Mode::Rows, sql, None).await;
            let err = res.expect_err(sql);
            assert_eq!(err.category, ErrorCategory::PermissionDenied, "{sql}");
            assert!(mock.executed.lock().unwrap().is_empty(), "{sql} ran");
        }
    }

    #[tokio::test]
    async fn a_completed_read_returns_its_rows() {
        let (_, res) = read(Mode::Rows, "SELECT * FROM t WHERE id = ?", None).await;
        let res = res.unwrap();
        assert_eq!(res.status, QueryStatus::Completed);
        assert!(res.error.is_none());
        assert_eq!(res.result_sets[0].rows.len(), 1);
    }

    #[tokio::test]
    async fn a_cancel_event_is_reported_as_cancelled_not_loaded() {
        let (_, res) = read(Mode::CancelEvent, "SELECT * FROM t WHERE id = ?", None).await;
        let res = res.unwrap();
        assert_eq!(res.status, QueryStatus::Cancelled);
        assert_eq!(res.error.unwrap().category, ErrorCategory::Cancelled);
        assert!(
            res.result_sets.is_empty(),
            "partial rows must not look loaded"
        );
    }

    #[tokio::test]
    async fn read_cancel_stops_a_running_read_on_the_server() {
        let cancel = ReadCancel::new();
        let trigger = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            trigger.cancel();
        });
        let (mock, res) = read(Mode::Hang, "SELECT * FROM t WHERE id = ?", Some(&cancel)).await;
        let res = res.unwrap();
        assert_eq!(res.status, QueryStatus::Cancelled);
        assert_eq!(res.error.unwrap().category, ErrorCategory::Cancelled);
        assert!(res.result_sets.is_empty());
        assert_eq!(mock.cancels.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn an_already_cancelled_read_never_starts() {
        let cancel = ReadCancel::new();
        cancel.cancel();
        let (mock, res) = read(Mode::Rows, "SELECT * FROM t WHERE id = ?", Some(&cancel)).await;
        assert_eq!(res.unwrap().status, QueryStatus::Cancelled);
        assert!(mock.executed.lock().unwrap().is_empty());
        assert_eq!(mock.cancels.load(Ordering::SeqCst), 0);
    }
}
