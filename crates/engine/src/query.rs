//! Query execution engine: dialect-aware statement boundaries, bounded streaming,
//! cancellation, EXPLAIN safety, and policy-aware query history recording.

use chrono::Utc;
use ds_db_core::{split_statements, statement_at_cursor, statement_hash};
use ds_domain::{
    AppError, AppResult, ColumnMeta, ConnectionProfile, DatabaseSession, ErrorCategory,
    ExecuteOptions, QueryAccess, QueryEvent, QueryHistoryEntry, QueryMetrics, QueryStatus, Row,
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

            let (tx, mut rx) = mpsc::channel(4);
            let sess = session.clone();
            let sql_clone = stmt_sql.clone();
            let timeout = std::time::Duration::from_secs(stmt_opts.timeout_secs.clamp(5, 3600));

            let exec_handle = tokio::spawn(async move {
                tokio::time::timeout(timeout, sess.execute_stream(&sql_clone, &[], stmt_opts, tx))
                    .await
            });

            let mut columns = Vec::new();
            let mut rows = Vec::new();
            let mut affected = None;
            let mut stmt_status = QueryStatus::Completed;

            while let Some(ev) = rx.recv().await {
                match ev {
                    QueryEvent::Columns { columns: cols, .. } => columns = cols,
                    QueryEvent::Batch { batch, .. } => rows.extend(batch.rows),
                    QueryEvent::Notice { message, .. } => warnings.push(message),
                    QueryEvent::ResultEnd { affected_rows, .. } => affected = affected_rows,
                    QueryEvent::Cancelled { .. } => stmt_status = QueryStatus::Cancelled,
                    QueryEvent::Failed { error, .. } => {
                        stmt_status = QueryStatus::Failed;
                        final_err = Some(error);
                    }
                    QueryEvent::ConnectionLost { error, .. } => {
                        stmt_status = QueryStatus::Failed;
                        final_err = Some(error);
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

            match joined {
                Ok(Ok(metrics)) => {
                    total_elapsed_ms += metrics.elapsed_ms;
                    total_rows += metrics.rows_received;
                    last_affected = metrics.affected_rows.or(affected);
                    preview_capped |= metrics.preview_capped;
                    warnings.extend(metrics.warnings);
                    if metrics.preview_capped {
                        stmt_status = QueryStatus::PartialCapReached;
                    }
                    all_sets.push(QueryResultSet {
                        columns,
                        rows,
                        affected_rows: last_affected,
                    });
                    final_status = stmt_status;
                }
                Ok(Err(err)) => {
                    final_status = if err.category == ErrorCategory::Cancelled {
                        QueryStatus::Cancelled
                    } else {
                        QueryStatus::Failed
                    };
                    if !columns.is_empty() || !rows.is_empty() {
                        all_sets.push(QueryResultSet {
                            columns,
                            rows,
                            affected_rows: None,
                        });
                    }
                    final_err = Some(err);
                    break;
                }
                Err(_) => {
                    let _ = session.cancel_active().await;
                    final_status = QueryStatus::Failed;
                    final_err = Some(AppError::new(
                        ErrorCategory::Timeout,
                        format!("Query exceeded timeout of {}s", options.timeout_secs),
                    ));
                    break;
                }
            }
        }

        // Record query history honoring per-profile privacy policy (Production omits SQL text by default)
        let joined_sql = statements.join(";\n");
        let entry = QueryHistoryEntry {
            id: Uuid::new_v4(),
            profile_id: profile.id,
            profile_name: profile.name.clone(),
            executed_at: Utc::now(),
            duration_ms: total_elapsed_ms,
            status: final_status,
            rows_affected_or_returned: last_affected.or(Some(total_rows as u64)),
            statement_hash: statement_hash(&joined_sql),
            sql_text: if profile.history_save_sql {
                Some(joined_sql)
            } else {
                None
            },
            favourite: false,
            source: options.source,
            access: Some(classify_statements(&statements)),
        };
        let _ = self.repo.record_history(&entry);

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
