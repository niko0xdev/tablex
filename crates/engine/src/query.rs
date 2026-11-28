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
}

fn timeout_error(timeout_secs: u64) -> AppError {
    AppError::new(
        ErrorCategory::Timeout,
        format!("Query exceeded timeout of {timeout_secs}s"),
    )
}

/// Streams one statement with the engine timeout (clamped to 5 s – 1 h), cancelling the
/// active query when it elapses. `Err` only when the worker task itself failed.
async fn run_statement(
    session: &Arc<dyn DatabaseSession>,
    sql: &str,
    params: &[TypedValue],
    opts: ExecuteOptions,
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
    };
    while let Some(ev) = rx.recv().await {
        match ev {
            QueryEvent::Columns { columns, .. } => run.columns = columns,
            QueryEvent::Batch { batch, .. } => run.rows.extend(batch.rows),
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
            let run = run_statement(session, stmt_sql, &[], stmt_opts).await?;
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
    pub async fn execute_read(
        &self,
        profile: &ConnectionProfile,
        session: &Arc<dyn DatabaseSession>,
        generation: u64,
        sql: &str,
        params: &[TypedValue],
        options: ExecuteOptions,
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
        let mut stmt_opts = options.clone();
        stmt_opts.job_id = Uuid::new_v4();
        stmt_opts.generation = generation;
        let run = run_statement(session, &statements[0], params, stmt_opts).await?;
        let mut warnings = run.notices;
        let (status, metrics, error, result_sets) = match run.outcome {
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
            RunOutcome::Failed(err) => {
                let status = if err.category == ErrorCategory::Cancelled {
                    QueryStatus::Cancelled
                } else {
                    QueryStatus::Failed
                };
                (status, None, Some(err), Vec::new())
            }
            RunOutcome::TimedOut => (
                QueryStatus::Failed,
                None,
                Some(timeout_error(options.timeout_secs)),
                Vec::new(),
            ),
        };
        let metrics = metrics.unwrap_or(QueryMetrics {
            elapsed_ms: 0,
            rows_received: 0,
            affected_rows: None,
            preview_capped: false,
            warnings: Vec::new(),
        });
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
