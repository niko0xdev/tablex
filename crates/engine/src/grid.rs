//! Data grid browse engine, server-side pagination, staged pending edits with undo,
//! and single-transaction optimistic-concurrency commit.

use ds_db_core::{build_browse_query, build_pending_edit_sql};
use ds_domain::{
    AppError, AppResult, ColumnMeta, ConnectionProfile, DatabaseSession, ErrorCategory,
    ExecuteOptions, GeneratedStatement, PendingEdit, QueryEvent, Row, TableBrowseQuery, TableMeta,
    TypedValue,
};
use std::sync::Arc;
use tokio::sync::mpsc;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct BrowsePage {
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<Row>,
    pub page_size: usize,
    pub page_offset: usize,
    pub has_more: bool,
    pub elapsed_ms: u64,
    pub performance_warning: Option<String>,
}

/// Client-side staged edit queue with undo/discard and SQL preview.
#[derive(Debug, Default, Clone)]
pub struct PendingEditQueue {
    edits: Vec<PendingEdit>,
}

impl PendingEditQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, edit: PendingEdit) {
        self.edits.push(edit);
    }

    pub fn undo_last(&mut self) -> Option<PendingEdit> {
        self.edits.pop()
    }

    pub fn remove(&mut self, id: Uuid) {
        self.edits.retain(|e| e.id != id);
    }

    pub fn discard_all(&mut self) {
        self.edits.clear();
    }

    pub fn len(&self) -> usize {
        self.edits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    pub fn items(&self) -> &[PendingEdit] {
        &self.edits
    }

    pub fn items_mut(&mut self) -> &mut [PendingEdit] {
        &mut self.edits
    }

    pub fn preview_statements(
        &self,
        engine: ds_domain::EngineKind,
    ) -> AppResult<Vec<(Uuid, GeneratedStatement)>> {
        let mut out = Vec::with_capacity(self.edits.len());
        for edit in &self.edits {
            out.push((edit.id, build_pending_edit_sql(engine, edit)?));
        }
        Ok(out)
    }
}

#[derive(Default)]
pub struct DataGridService;

impl DataGridService {
    pub fn new() -> Self {
        Self
    }

    pub async fn fetch_page(
        &self,
        profile: &ConnectionProfile,
        session: &Arc<dyn DatabaseSession>,
        generation: u64,
        query: &TableBrowseQuery,
    ) -> AppResult<BrowsePage> {
        let (sql, params, perf_warning) = build_browse_query(profile.engine, query)?;
        let (tx, mut rx) = mpsc::channel(4);
        let opts = ExecuteOptions {
            job_id: Uuid::new_v4(),
            generation,
            batch_rows: query.page_size.clamp(25, 1024),
            preview_row_cap: query.page_size.clamp(25, 5000) + 1,
            timeout_secs: profile.query_timeout_secs,
            ..Default::default()
        };

        let sess = session.clone();
        let exec = tokio::spawn(async move { sess.execute_stream(&sql, &params, opts, tx).await });

        let mut columns = Vec::new();
        let mut rows = Vec::new();
        while let Some(ev) = rx.recv().await {
            match ev {
                QueryEvent::Columns { columns: c, .. } => columns = c,
                QueryEvent::Batch { batch, .. } => rows.extend(batch.rows),
                _ => {}
            }
        }

        let metrics = exec
            .await
            .map_err(|e| AppError::new(ErrorCategory::DbError, e.to_string()))??;

        let has_more = rows.len() > query.page_size;
        if has_more {
            rows.truncate(query.page_size);
        }

        Ok(BrowsePage {
            columns,
            rows,
            page_size: query.page_size,
            page_offset: query.page_offset,
            has_more,
            elapsed_ms: metrics.elapsed_ms,
            performance_warning: perf_warning,
        })
    }

    /// Commits all staged edits atomically in a single transaction with optimistic-concurrency verification.
    /// Rolls back the entire batch on conflict (affected rows != expected) and marks the conflicting edit.
    pub async fn commit_pending_edits(
        &self,
        profile: &ConnectionProfile,
        table_meta: &TableMeta,
        session: &Arc<dyn DatabaseSession>,
        queue: &mut PendingEditQueue,
    ) -> AppResult<usize> {
        if profile.readonly {
            return Err(AppError::permission_denied(
                "Cannot commit pending edits on a read-only connection profile.",
            ));
        }
        if table_meta.stable_key_columns().is_none()
            && queue
                .items()
                .iter()
                .any(|e| !matches!(e.op, ds_domain::EditOp::Insert { .. }))
        {
            return Err(AppError::new(
                ErrorCategory::Conflict,
                "Row editing is blocked because this table has no primary key or non-null unique key.",
            ));
        }
        if queue.is_empty() {
            return Ok(0);
        }

        let stmts = queue.preview_statements(profile.engine)?;
        session.begin_transaction(false).await?;

        for (edit_id, stmt) in &stmts {
            match session.execute_dml(&stmt.sql, &stmt.params).await {
                Ok(affected) => {
                    if affected != stmt.expected_affected_rows {
                        let _ = session.rollback_transaction().await;
                        if let Some(item) = queue.items_mut().iter_mut().find(|e| e.id == *edit_id)
                        {
                            item.conflict = Some(format!(
                                "Optimistic concurrency conflict: expected {} affected row, server modified {}. Entire batch rolled back.",
                                stmt.expected_affected_rows, affected
                            ));
                        }
                        return Err(AppError::new(
                            ErrorCategory::Conflict,
                            format!(
                                "Row changed concurrently on server (expected {} row affected, got {}). All pending edits were rolled back.",
                                stmt.expected_affected_rows, affected
                            ),
                        )
                        .with_remediation("Refresh table data and review/reapply your pending edits."));
                    }
                }
                Err(e) => {
                    let _ = session.rollback_transaction().await;
                    if let Some(item) = queue.items_mut().iter_mut().find(|x| x.id == *edit_id) {
                        item.conflict = Some(e.message.clone());
                    }
                    return Err(e);
                }
            }
        }

        session.commit_transaction().await?;
        let committed = queue.len();
        queue.discard_all();
        Ok(committed)
    }

    /// Formats selected grid cells as TSV for clipboard copying, honoring a hard byte cap.
    pub fn format_tsv(rows: &[&Row], max_bytes: usize) -> AppResult<String> {
        let mut out = String::new();
        for (idx, row) in rows.iter().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            for (c_idx, cell) in row.cells.iter().enumerate() {
                if c_idx > 0 {
                    out.push('\t');
                }
                let text = match cell {
                    TypedValue::Null => String::new(),
                    other => other.display_full().replace(['\t', '\n', '\r'], " "),
                };
                if out.len() + text.len() > max_bytes {
                    return Err(AppError::new(
                        ErrorCategory::Unsupported,
                        format!(
                            "Selection exceeds clipboard cap ({} KiB). Use CSV/JSON Export instead.",
                            max_bytes / 1024
                        ),
                    ));
                }
                out.push_str(&text);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ds_db_drivers::SqliteDriver;
    use ds_domain::{DatabaseDriver, EditOp, PendingEdit, ResolvedEndpoint, RowKey};
    use tempfile::TempDir;

    #[tokio::test]
    async fn optimistic_concurrency_conflict_rolls_back_entire_batch() {
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("conflict.sqlite3");
        let profile = ConnectionProfile::new_sqlite("Conflict Test", db_path);
        let ep = ResolvedEndpoint {
            dial_host: "localhost".to_string(),
            dial_port: 0,
            original_host: "localhost".to_string(),
            original_port: 0,
            tls_boundary_note: None,
            lease_id: None,
        };
        let session = SqliteDriver.connect(&profile, &ep, None).await.unwrap();
        session
            .execute_dml(
                "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL)",
                &[],
            )
            .await
            .unwrap();
        session
            .execute_dml(
                "INSERT INTO items (id, name) VALUES (1, 'v1'), (2, 'v2')",
                &[],
            )
            .await
            .unwrap();
        let meta = session.describe_table("main", "items").await.unwrap();

        let mut queue = PendingEditQueue::new();
        // First edit is valid
        queue.push(PendingEdit {
            id: Uuid::new_v4(),
            namespace: "main".to_string(),
            table: "items".to_string(),
            op: EditOp::Update {
                key: RowKey {
                    columns: vec![("id".to_string(), TypedValue::Int(1))],
                },
                original_values: vec![("name".to_string(), TypedValue::Text("v1".to_string()))],
                new_values: vec![("name".to_string(), TypedValue::Text("v1_new".to_string()))],
            },
            conflict: None,
        });
        // Second edit has stale original value ("stale_v2" instead of "v2") -> triggers conflict!
        queue.push(PendingEdit {
            id: Uuid::new_v4(),
            namespace: "main".to_string(),
            table: "items".to_string(),
            op: EditOp::Update {
                key: RowKey {
                    columns: vec![("id".to_string(), TypedValue::Int(2))],
                },
                original_values: vec![(
                    "name".to_string(),
                    TypedValue::Text("stale_v2".to_string()),
                )],
                new_values: vec![("name".to_string(), TypedValue::Text("v2_new".to_string()))],
            },
            conflict: None,
        });

        let svc = DataGridService::new();
        let err = svc
            .commit_pending_edits(&profile, &meta, &session, &mut queue)
            .await
            .unwrap_err();
        assert_eq!(err.category, ErrorCategory::Conflict);
        // Queue retained and second item marked with conflict message
        assert_eq!(queue.len(), 2);
        assert!(queue.items()[1].conflict.is_some());

        // Verify item 1 was rolled back and still equals 'v1'
        let page = svc
            .fetch_page(
                &profile,
                &session,
                1,
                &TableBrowseQuery {
                    namespace: "main".to_string(),
                    table: "items".to_string(),
                    filters: vec![],
                    raw_where: None,
                    sort_by: Some(("id".to_string(), ds_domain::SortDirection::Asc)),
                    tie_breaker_columns: vec![],
                    page_size: 10,
                    page_offset: 0,
                    keyset_after: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(page.rows[0].cells[1], TypedValue::Text("v1".to_string()));
    }
}
