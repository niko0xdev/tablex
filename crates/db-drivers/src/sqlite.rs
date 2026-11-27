//! SQLite driver built on bundled `rusqlite`.
//!
//! Features:
//! - True read-only enforcement (`SQLITE_OPEN_READ_ONLY` + authorizer policy).
//! - Real cancellation via `rusqlite::InterruptHandle`.
//! - Full metadata introspection (`sqlite_schema`, `PRAGMA table_info/index_list/foreign_key_list`).
//! - Bounded streaming batches and lossless `TypedValue` decoding.

use async_trait::async_trait;
use chrono::Utc;
use ds_db_core::quote_ident;
use ds_domain::{
    AppError, AppResult, ColumnMeta, ColumnSchema, ConnectionProfile, DatabaseDriver,
    DatabaseSession, EngineCapabilities, EngineKind, ErrorCategory, ExecuteOptions, ForeignKeyMeta,
    IndexMeta, NamespaceMeta, QueryEvent, QueryMetrics, ReadOnlyEnforcement, ResolvedEndpoint,
    ResultBatch, Row, SchemaObject, SchemaObjectKind, SecretString, TableMeta, TransactionState,
    TypedValue,
};
use rusqlite::hooks::{Action, AuthAction, AuthContext, Authorization};
use rusqlite::types::{ToSqlOutput, Value as SqlValue, ValueRef};
use rusqlite::{Connection, InterruptHandle, OpenFlags, ToSql};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::mpsc;

pub struct SqliteDriver;

impl SqliteDriver {
    pub fn capabilities_static() -> EngineCapabilities {
        EngineCapabilities {
            transactions: true,
            transactional_ddl: true,
            query_cancel: true,
            multiple_results: false,
            explain: true,
            schemas: true,
            editable_views: false,
            returning_clause: true,
            iam_auth: false,
            tls: false,
        }
    }
}

#[async_trait]
impl DatabaseDriver for SqliteDriver {
    fn engine(&self) -> EngineKind {
        EngineKind::Sqlite
    }

    fn capabilities(&self) -> EngineCapabilities {
        Self::capabilities_static()
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        _endpoint: &ResolvedEndpoint,
        _secret: Option<&SecretString>,
    ) -> AppResult<Arc<dyn DatabaseSession>> {
        let path = profile.sqlite_path.clone().ok_or_else(|| {
            AppError::new(
                ErrorCategory::Unsupported,
                "SQLite profile missing file path",
            )
        })?;
        let readonly = profile.readonly;
        let timeout_ms = (profile.connect_timeout_secs * 1000).clamp(1000, 60_000) as i32;

        let session = tokio::task::spawn_blocking(move || -> AppResult<SqliteSession> {
            let flags = if readonly {
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
            } else {
                OpenFlags::SQLITE_OPEN_READ_WRITE
                    | OpenFlags::SQLITE_OPEN_CREATE
                    | OpenFlags::SQLITE_OPEN_NO_MUTEX
            };

            let mut conn = Connection::open_with_flags(&path, flags).map_err(|e| {
                AppError::new(
                    ErrorCategory::LocalStorage,
                    format!("Failed to open SQLite database {}: {e}", path.display()),
                )
            })?;

            conn.busy_timeout(std::time::Duration::from_millis(timeout_ms as u64))
                .map_err(map_sqlite_err)?;

            if readonly {
                conn.execute_batch("PRAGMA query_only = ON;")
                    .map_err(map_sqlite_err)?;
                conn.authorizer(Some(|ctx: AuthContext<'_>| match ctx.action {
                    AuthAction::Select
                    | AuthAction::Read { .. }
                    | AuthAction::Function { .. }
                    | AuthAction::Pragma { .. } => Authorization::Allow,
                    _ => Authorization::Deny,
                }))
                .map_err(map_sqlite_err)?;
            } else {
                let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
            }

            let interrupt = conn.get_interrupt_handle();
            Ok(SqliteSession {
                conn: Arc::new(Mutex::new(conn)),
                interrupt,
                readonly,
                tx_state: Arc::new(Mutex::new(TransactionState::Idle)),
            })
        })
        .await
        .map_err(|e| {
            AppError::new(
                ErrorCategory::DbError,
                format!("SQLite connect task failed: {e}"),
            )
        })??;

        Ok(Arc::new(session))
    }
}

pub struct SqliteSession {
    conn: Arc<Mutex<Connection>>,
    interrupt: InterruptHandle,
    readonly: bool,
    tx_state: Arc<Mutex<TransactionState>>,
}

struct TypedParam(TypedValue);

impl ToSql for TypedParam {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        match &self.0 {
            TypedValue::Null | TypedValue::Default => Ok(ToSqlOutput::Owned(SqlValue::Null)),
            TypedValue::Bool(b) => Ok(ToSqlOutput::Owned(SqlValue::Integer(i64::from(*b)))),
            TypedValue::Int(i) => Ok(ToSqlOutput::Owned(SqlValue::Integer(*i))),
            TypedValue::UInt(u) => {
                if let Ok(i) = i64::try_from(*u) {
                    Ok(ToSqlOutput::Owned(SqlValue::Integer(i)))
                } else {
                    Ok(ToSqlOutput::Owned(SqlValue::Text(u.to_string())))
                }
            }
            TypedValue::Decimal(d) => Ok(ToSqlOutput::Owned(SqlValue::Text(d.to_string()))),
            TypedValue::Float(f) => Ok(ToSqlOutput::Owned(SqlValue::Real(*f))),
            TypedValue::Text(s)
            | TypedValue::Date(s)
            | TypedValue::Time(s)
            | TypedValue::Timestamp(s) => Ok(ToSqlOutput::Borrowed(ValueRef::Text(s.as_bytes()))),
            TypedValue::Bytes(b) => Ok(ToSqlOutput::Borrowed(ValueRef::Blob(b.as_slice()))),
            TypedValue::Uuid(u) => Ok(ToSqlOutput::Owned(SqlValue::Text(u.to_string()))),
            TypedValue::Json(v) => Ok(ToSqlOutput::Owned(SqlValue::Text(v.to_string()))),
            TypedValue::Array(items) => Ok(ToSqlOutput::Owned(SqlValue::Text(
                serde_json::to_string(items).unwrap_or_default(),
            ))),
            TypedValue::Opaque { display, .. } => {
                Ok(ToSqlOutput::Borrowed(ValueRef::Text(display.as_bytes())))
            }
        }
    }
}

fn decode_value(v: ValueRef<'_>) -> TypedValue {
    match v {
        ValueRef::Null => TypedValue::Null,
        ValueRef::Integer(i) => TypedValue::Int(i),
        ValueRef::Real(f) => TypedValue::Float(f),
        ValueRef::Text(bytes) => TypedValue::Text(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => TypedValue::Bytes(bytes.to_vec()),
    }
}

#[async_trait]
impl DatabaseSession for SqliteSession {
    fn engine(&self) -> EngineKind {
        EngineKind::Sqlite
    }

    fn capabilities(&self) -> EngineCapabilities {
        SqliteDriver::capabilities_static()
    }

    fn readonly_enforcement(&self) -> ReadOnlyEnforcement {
        if self.readonly {
            ReadOnlyEnforcement::EnforcedServerAndClient
        } else {
            ReadOnlyEnforcement::ReadWrite
        }
    }

    fn transaction_state(&self) -> TransactionState {
        *self.tx_state.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn ping(&self) -> AppResult<()> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| AppError::local_storage("SQLite lock poisoned"))?;
            let val: i64 = guard
                .query_row("SELECT 1", [], |r| r.get(0))
                .map_err(map_sqlite_err)?;
            if val == 1 {
                Ok(())
            } else {
                Err(AppError::new(
                    ErrorCategory::DbError,
                    "Unexpected ping response",
                ))
            }
        })
        .await
        .map_err(|e| AppError::new(ErrorCategory::DbError, e.to_string()))?
    }

    async fn execute_stream(
        &self,
        sql: &str,
        params: &[TypedValue],
        options: ExecuteOptions,
        tx: mpsc::Sender<QueryEvent>,
    ) -> AppResult<QueryMetrics> {
        let conn = self.conn.clone();
        let sql_owned = sql.to_string();
        let params_owned: Vec<TypedValue> = params.to_vec();

        tokio::task::spawn_blocking(move || -> AppResult<QueryMetrics> {
            let start = Instant::now();
            let mut seq: u64 = 1;
            let _ = tx.blocking_send(QueryEvent::Started {
                job_id: options.job_id,
                generation: options.generation,
                sequence: seq,
                started_at: Utc::now(),
            });
            seq += 1;

            let guard = conn.lock().map_err(|_| AppError::local_storage("SQLite lock poisoned"))?;
            let mut stmt = match guard.prepare(&sql_owned) {
                Ok(s) => s,
                Err(e) => {
                    let app_err = map_sqlite_err(e);
                    let _ = tx.blocking_send(QueryEvent::Failed {
                        job_id: options.job_id,
                        generation: options.generation,
                        sequence: seq,
                        error: app_err.clone(),
                        partial_rows: 0,
                    });
                    return Err(app_err);
                }
            };

            let col_count = stmt.column_count();
            let bound: Vec<TypedParam> = params_owned.into_iter().map(TypedParam).collect();
            let param_refs: Vec<&dyn ToSql> = bound.iter().map(|p| p as &dyn ToSql).collect();

            if col_count == 0 {
                let affected = match stmt.execute(param_refs.as_slice()) {
                    Ok(n) => n as u64,
                    Err(e) => {
                        let app_err = map_sqlite_err(e);
                        let _ = tx.blocking_send(QueryEvent::Failed {
                            job_id: options.job_id,
                            generation: options.generation,
                            sequence: seq,
                            error: app_err.clone(),
                            partial_rows: 0,
                        });
                        return Err(app_err);
                    }
                };
                let metrics = QueryMetrics {
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    rows_received: 0,
                    affected_rows: Some(affected),
                    preview_capped: false,
                    warnings: Vec::new(),
                };
                let _ = tx.blocking_send(QueryEvent::ResultEnd {
                    job_id: options.job_id,
                    generation: options.generation,
                    sequence: seq,
                    result_set_id: 0,
                    affected_rows: Some(affected),
                });
                seq += 1;
                let _ = tx.blocking_send(QueryEvent::Completed {
                    job_id: options.job_id,
                    generation: options.generation,
                    sequence: seq,
                    metrics: metrics.clone(),
                });
                return Ok(metrics);
            }

            let columns: Vec<ColumnMeta> = (0..col_count)
                .map(|i| ColumnMeta {
                    name: stmt.column_name(i).unwrap_or("column").to_string(),
                    type_name: "DYNAMIC".to_string(),
                    nullable: None,
                })
                .collect();

            let _ = tx.blocking_send(QueryEvent::Columns {
                job_id: options.job_id,
                generation: options.generation,
                sequence: seq,
                result_set_id: 0,
                columns,
            });
            seq += 1;

            let mut rows_cursor = match stmt.query(param_refs.as_slice()) {
                Ok(r) => r,
                Err(e) => {
                    let app_err = map_sqlite_err(e);
                    let _ = tx.blocking_send(QueryEvent::Failed {
                        job_id: options.job_id,
                        generation: options.generation,
                        sequence: seq,
                        error: app_err.clone(),
                        partial_rows: 0,
                    });
                    return Err(app_err);
                }
            };

            let mut batch_rows = Vec::with_capacity(options.batch_rows.min(1024));
            let mut batch_bytes = 0usize;
            let mut total_rows = 0usize;
            let mut total_bytes = 0usize;
            let mut preview_capped = false;
            let mut warnings = Vec::new();

            loop {
                match rows_cursor.next() {
                    Ok(Some(row)) => {
                        let mut cells = Vec::with_capacity(col_count);
                        for i in 0..col_count {
                            let val = row.get_ref(i).map(decode_value).unwrap_or(TypedValue::Null);
                            cells.push(val);
                        }
                        let r = Row { cells };
                        let r_bytes = r.approx_bytes();
                        batch_bytes += r_bytes;
                        total_bytes += r_bytes;
                        total_rows += 1;
                        batch_rows.push(r);

                        if batch_rows.len() >= options.batch_rows
                            || batch_bytes >= options.batch_max_bytes
                        {
                            let batch = ResultBatch {
                                job_id: options.job_id,
                                result_set_id: 0,
                                sequence: seq,
                                rows: std::mem::take(&mut batch_rows),
                                byte_count: batch_bytes,
                            };
                            seq += 1;
                            batch_bytes = 0;
                            if tx
                                .blocking_send(QueryEvent::Batch {
                                    generation: options.generation,
                                    batch,
                                })
                                .is_err()
                            {
                                break;
                            }
                        }

                        if total_rows >= options.preview_row_cap
                            || total_bytes >= options.preview_byte_cap
                        {
                            preview_capped = true;
                            warnings.push(format!(
                                "Preview cap reached ({total_rows} rows / {:.1} MiB). Use Export for full streaming results.",
                                total_bytes as f64 / (1024.0 * 1024.0)
                            ));
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        let app_err = map_sqlite_err(e);
                        if app_err.category == ErrorCategory::Cancelled {
                            let metrics = QueryMetrics {
                                elapsed_ms: start.elapsed().as_millis() as u64,
                                rows_received: total_rows,
                                affected_rows: None,
                                preview_capped,
                                warnings,
                            };
                            let _ = tx.blocking_send(QueryEvent::Cancelled {
                                job_id: options.job_id,
                                generation: options.generation,
                                sequence: seq,
                                metrics: metrics.clone(),
                            });
                            return Ok(metrics);
                        }
                        let _ = tx.blocking_send(QueryEvent::Failed {
                            job_id: options.job_id,
                            generation: options.generation,
                            sequence: seq,
                            error: app_err.clone(),
                            partial_rows: total_rows,
                        });
                        return Err(app_err);
                    }
                }
            }

            if !batch_rows.is_empty() {
                let batch = ResultBatch {
                    job_id: options.job_id,
                    result_set_id: 0,
                    sequence: seq,
                    rows: batch_rows,
                    byte_count: batch_bytes,
                };
                seq += 1;
                let _ = tx.blocking_send(QueryEvent::Batch {
                    generation: options.generation,
                    batch,
                });
            }

            let _ = tx.blocking_send(QueryEvent::ResultEnd {
                job_id: options.job_id,
                generation: options.generation,
                sequence: seq,
                result_set_id: 0,
                affected_rows: None,
            });
            seq += 1;

            let metrics = QueryMetrics {
                elapsed_ms: start.elapsed().as_millis() as u64,
                rows_received: total_rows,
                affected_rows: None,
                preview_capped,
                warnings,
            };
            let _ = tx.blocking_send(QueryEvent::Completed {
                job_id: options.job_id,
                generation: options.generation,
                sequence: seq,
                metrics: metrics.clone(),
            });
            Ok(metrics)
        })
        .await
        .map_err(|e| AppError::new(ErrorCategory::DbError, e.to_string()))?
    }

    async fn execute_dml(&self, sql: &str, params: &[TypedValue]) -> AppResult<u64> {
        let conn = self.conn.clone();
        let sql_owned = sql.to_string();
        let params_owned: Vec<TypedValue> = params.to_vec();
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| AppError::local_storage("SQLite lock poisoned"))?;
            let bound: Vec<TypedParam> = params_owned.into_iter().map(TypedParam).collect();
            let refs: Vec<&dyn ToSql> = bound.iter().map(|p| p as &dyn ToSql).collect();
            let affected = guard
                .execute(&sql_owned, refs.as_slice())
                .map_err(map_sqlite_err)?;
            Ok(affected as u64)
        })
        .await
        .map_err(|e| AppError::new(ErrorCategory::DbError, e.to_string()))?
    }

    async fn cancel_active(&self) -> AppResult<()> {
        self.interrupt.interrupt();
        Ok(())
    }

    async fn begin_transaction(&self, _read_only: bool) -> AppResult<()> {
        let conn = self.conn.clone();
        let tx_state = self.tx_state.clone();
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| AppError::local_storage("SQLite lock poisoned"))?;
            guard
                .execute_batch("BEGIN TRANSACTION;")
                .map_err(map_sqlite_err)?;
            *tx_state.lock().unwrap_or_else(|e| e.into_inner()) = TransactionState::Active;
            Ok(())
        })
        .await
        .map_err(|e| AppError::new(ErrorCategory::DbError, e.to_string()))?
    }

    async fn commit_transaction(&self) -> AppResult<()> {
        let conn = self.conn.clone();
        let tx_state = self.tx_state.clone();
        tokio::task::spawn_blocking(move || {
            *tx_state.lock().unwrap_or_else(|e| e.into_inner()) = TransactionState::Committing;
            let guard = conn
                .lock()
                .map_err(|_| AppError::local_storage("SQLite lock poisoned"))?;
            match guard.execute_batch("COMMIT;") {
                Ok(()) => {
                    *tx_state.lock().unwrap_or_else(|e| e.into_inner()) =
                        TransactionState::Committed;
                    Ok(())
                }
                Err(e) => {
                    *tx_state.lock().unwrap_or_else(|e| e.into_inner()) = TransactionState::Failed;
                    Err(map_sqlite_err(e))
                }
            }
        })
        .await
        .map_err(|e| AppError::new(ErrorCategory::DbError, e.to_string()))?
    }

    async fn rollback_transaction(&self) -> AppResult<()> {
        let conn = self.conn.clone();
        let tx_state = self.tx_state.clone();
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| AppError::local_storage("SQLite lock poisoned"))?;
            guard.execute_batch("ROLLBACK;").map_err(map_sqlite_err)?;
            *tx_state.lock().unwrap_or_else(|e| e.into_inner()) = TransactionState::RolledBack;
            Ok(())
        })
        .await
        .map_err(|e| AppError::new(ErrorCategory::DbError, e.to_string()))?
    }

    async fn list_namespaces(&self) -> AppResult<Vec<NamespaceMeta>> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| AppError::local_storage("SQLite lock poisoned"))?;
            let mut stmt = guard
                .prepare("PRAGMA database_list")
                .map_err(map_sqlite_err)?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(1))
                .map_err(map_sqlite_err)?;
            let mut out = Vec::new();
            for r in rows {
                let name = r.map_err(map_sqlite_err)?;
                out.push(NamespaceMeta {
                    is_system: name == "temp",
                    name,
                });
            }
            Ok(out)
        })
        .await
        .map_err(|e| AppError::new(ErrorCategory::DbError, e.to_string()))?
    }

    async fn list_objects(&self, namespace: &str) -> AppResult<Vec<SchemaObject>> {
        let conn = self.conn.clone();
        let ns = if namespace.is_empty() {
            "main".to_string()
        } else {
            namespace.to_string()
        };
        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| AppError::local_storage("SQLite lock poisoned"))?;
            let qns = quote_ident(EngineKind::Sqlite, &ns)?;
            let sql = format!(
                "SELECT name, type FROM {qns}.sqlite_schema
                 WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%'
                 ORDER BY type ASC, name ASC"
            );
            let mut stmt = guard.prepare(&sql).map_err(map_sqlite_err)?;
            let rows = stmt
                .query_map([], |row| {
                    let name: String = row.get(0)?;
                    let kind_str: String = row.get(1)?;
                    Ok((name, kind_str))
                })
                .map_err(map_sqlite_err)?;
            let mut out = Vec::new();
            for r in rows {
                let (name, kind_str) = r.map_err(map_sqlite_err)?;
                let kind = if kind_str == "view" {
                    SchemaObjectKind::View
                } else {
                    SchemaObjectKind::Table
                };
                out.push(SchemaObject {
                    namespace: ns.clone(),
                    name,
                    kind,
                    approx_row_count: None,
                });
            }
            Ok(out)
        })
        .await
        .map_err(|e| AppError::new(ErrorCategory::DbError, e.to_string()))?
    }

    async fn describe_table(&self, namespace: &str, table: &str) -> AppResult<TableMeta> {
        let conn = self.conn.clone();
        let ns = if namespace.is_empty() {
            "main".to_string()
        } else {
            namespace.to_string()
        };
        let table_owned = table.to_string();

        tokio::task::spawn_blocking(move || {
            let guard = conn
                .lock()
                .map_err(|_| AppError::local_storage("SQLite lock poisoned"))?;
            let qns = quote_ident(EngineKind::Sqlite, &ns)?;
            let qt = quote_ident(EngineKind::Sqlite, &table_owned)?;

            let (obj_type, ddl): (String, Option<String>) = guard
                .query_row(
                    &format!("SELECT type, sql FROM {qns}.sqlite_schema WHERE name = ?1"),
                    [&table_owned],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(map_sqlite_err)?;

            let kind = if obj_type == "view" {
                SchemaObjectKind::View
            } else {
                SchemaObjectKind::Table
            };

            let mut columns = Vec::new();
            let mut pk_pairs: Vec<(i64, String)> = Vec::new();
            {
                let mut stmt = guard
                    .prepare(&format!("PRAGMA {qns}.table_info({qt})"))
                    .map_err(map_sqlite_err)?;
                let rows = stmt
                    .query_map([], |row| {
                        let cid: usize = row.get::<_, i64>(0)? as usize;
                        let name: String = row.get(1)?;
                        let data_type: String = row.get(2)?;
                        let notnull: i64 = row.get(3)?;
                        let dflt: Option<String> = row.get(4)?;
                        let pk: i64 = row.get(5)?;
                        Ok((cid, name, data_type, notnull, dflt, pk))
                    })
                    .map_err(map_sqlite_err)?;
                for r in rows {
                    let (cid, name, data_type, notnull, dflt, pk) = r.map_err(map_sqlite_err)?;
                    if pk > 0 {
                        pk_pairs.push((pk, name.clone()));
                    }
                    columns.push(ColumnSchema {
                        name,
                        data_type: if data_type.is_empty() {
                            "DYNAMIC".to_string()
                        } else {
                            data_type
                        },
                        nullable: notnull == 0 && pk == 0,
                        default_expr: dflt,
                        is_primary_key: pk > 0,
                        is_unique: false,
                        comment: None,
                        ordinal: cid,
                    });
                }
            }
            pk_pairs.sort_by_key(|(ord, _)| *ord);
            let primary_key_columns: Vec<String> = pk_pairs.into_iter().map(|(_, n)| n).collect();

            // Indexes
            let mut indexes = Vec::new();
            if kind == SchemaObjectKind::Table {
                let mut idx_stmt = guard
                    .prepare(&format!("PRAGMA {qns}.index_list({qt})"))
                    .map_err(map_sqlite_err)?;
                let idx_rows = idx_stmt
                    .query_map([], |row| {
                        let name: String = row.get(1)?;
                        let unique: i64 = row.get(2)?;
                        let origin: String = row.get(3)?;
                        Ok((name, unique != 0, origin == "pk"))
                    })
                    .map_err(map_sqlite_err)?;
                for ir in idx_rows {
                    let (idx_name, is_unique, is_primary) = ir.map_err(map_sqlite_err)?;
                    let qidx = quote_ident(EngineKind::Sqlite, &idx_name)?;
                    let mut info_stmt = guard
                        .prepare(&format!("PRAGMA {qns}.index_info({qidx})"))
                        .map_err(map_sqlite_err)?;
                    let col_names: Vec<String> = info_stmt
                        .query_map([], |r| r.get::<_, Option<String>>(2))
                        .map_err(map_sqlite_err)?
                        .filter_map(|x| x.ok().flatten())
                        .collect();
                    if is_unique
                        && col_names.len() == 1
                        && let Some(c) = columns.iter_mut().find(|c| c.name == col_names[0])
                    {
                        c.is_unique = true;
                    }
                    indexes.push(IndexMeta {
                        name: idx_name,
                        columns: col_names,
                        is_unique,
                        is_primary,
                        definition: None,
                    });
                }
            }

            // Foreign keys
            let mut fk_map: std::collections::BTreeMap<i64, ForeignKeyMeta> =
                std::collections::BTreeMap::new();
            if kind == SchemaObjectKind::Table {
                let mut fk_stmt = guard
                    .prepare(&format!("PRAGMA {qns}.foreign_key_list({qt})"))
                    .map_err(map_sqlite_err)?;
                let fk_rows = fk_stmt
                    .query_map([], |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, String>(4)?,
                            row.get::<_, String>(5)?,
                            row.get::<_, String>(6)?,
                        ))
                    })
                    .map_err(map_sqlite_err)?;
                for fr in fk_rows {
                    let (id, ref_table, from_col, to_col, on_update, on_delete) =
                        fr.map_err(map_sqlite_err)?;
                    let entry = fk_map.entry(id).or_insert_with(|| ForeignKeyMeta {
                        name: format!("fk_{table_owned}_{id}"),
                        columns: Vec::new(),
                        referenced_namespace: Some(ns.clone()),
                        referenced_table: ref_table,
                        referenced_columns: Vec::new(),
                        on_delete: Some(on_delete),
                        on_update: Some(on_update),
                    });
                    entry.columns.push(from_col);
                    entry.referenced_columns.push(to_col);
                }
            }

            let is_without_rowid = ddl
                .as_deref()
                .is_some_and(|d| d.to_ascii_uppercase().contains("WITHOUT ROWID"));

            Ok(TableMeta {
                namespace: ns,
                name: table_owned,
                kind,
                columns,
                primary_key_columns,
                indexes,
                foreign_keys: fk_map.into_values().collect(),
                ddl,
                ddl_warning: None,
                supports_rowid_fallback: kind == SchemaObjectKind::Table && !is_without_rowid,
            })
        })
        .await
        .map_err(|e| AppError::new(ErrorCategory::DbError, e.to_string()))?
    }

    async fn close(&self) -> AppResult<()> {
        Ok(())
    }
}

fn map_sqlite_err(err: rusqlite::Error) -> AppError {
    match &err {
        rusqlite::Error::SqliteFailure(ffi, msg) => match ffi.code {
            rusqlite::ErrorCode::OperationInterrupted => {
                AppError::cancelled("SQLite query cancelled by user")
            }
            rusqlite::ErrorCode::AuthorizationForStatementDenied
            | rusqlite::ErrorCode::ReadOnly => AppError::permission_denied(
                "Mutation rejected: SQLite connection is open in enforced read-only mode",
            )
            .with_detail(msg.clone().unwrap_or_default()),
            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                AppError::new(ErrorCategory::Timeout, "SQLite database is locked or busy")
                    .with_detail(msg.clone().unwrap_or_default())
            }
            _ => AppError::new(ErrorCategory::DbError, format!("SQLite error: {err}"))
                .with_error_code(format!("{:?}", ffi.code)),
        },
        _ => AppError::new(ErrorCategory::DbError, format!("SQLite error: {err}")),
    }
}

// Keep unused Action import warning away while keeping hook API explicit.
const _: Option<Action> = None;

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn sqlite_full_lifecycle_introspection_streaming_and_readonly_enforcement() {
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("test.sqlite3");

        let profile = ConnectionProfile::new_sqlite("Local Test", db_path.clone());
        let ep = ResolvedEndpoint {
            dial_host: "localhost".to_string(),
            dial_port: 0,
            original_host: "localhost".to_string(),
            original_port: 0,
            tls_boundary_note: None,
            lease_id: None,
        };

        let driver = SqliteDriver;
        let session = driver.connect(&profile, &ep, None).await.unwrap();
        session.ping().await.unwrap();
        assert_eq!(
            session.readonly_enforcement(),
            ReadOnlyEnforcement::ReadWrite
        );

        session
            .execute_dml(
                "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, balance TEXT, payload BLOB)",
                &[],
            )
            .await
            .unwrap();
        session
            .execute_dml(
                "INSERT INTO users (id, name, balance, payload) VALUES (?, ?, ?, ?)",
                &[
                    TypedValue::Int(1),
                    TypedValue::Text("Niko".to_string()),
                    TypedValue::Text("12345678901234567890.12345".to_string()),
                    TypedValue::Bytes(vec![0xDE, 0xAD, 0xBE, 0xEF]),
                ],
            )
            .await
            .unwrap();

        // Introspect
        let objects = session.list_objects("main").await.unwrap();
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].name, "users");
        let meta = session.describe_table("main", "users").await.unwrap();
        assert_eq!(meta.primary_key_columns, vec!["id"]);
        assert_eq!(meta.columns.len(), 4);

        // Stream query with concurrent backpressure consumer
        let (tx, mut rx) = mpsc::channel(4);
        let sess_stream = session.clone();
        let exec = tokio::spawn(async move {
            sess_stream
                .execute_stream(
                    "SELECT id, name, balance, payload FROM users",
                    &[],
                    ExecuteOptions::default(),
                    tx,
                )
                .await
        });
        let mut saw_batch = false;
        while let Some(ev) = rx.recv().await {
            if let QueryEvent::Batch { batch, .. } = ev {
                assert_eq!(batch.rows[0].cells[1], TypedValue::Text("Niko".to_string()));
                assert_eq!(
                    batch.rows[0].cells[3],
                    TypedValue::Bytes(vec![0xDE, 0xAD, 0xBE, 0xEF])
                );
                saw_batch = true;
            }
        }
        let metrics = exec.await.unwrap().unwrap();
        assert_eq!(metrics.rows_received, 1);
        assert!(saw_batch);

        // Reconnect in enforced Read-Only mode and verify mutation is blocked at engine level
        let mut ro_profile = profile.clone();
        ro_profile.readonly = true;
        let ro_session = driver.connect(&ro_profile, &ep, None).await.unwrap();
        assert_eq!(
            ro_session.readonly_enforcement(),
            ReadOnlyEnforcement::EnforcedServerAndClient
        );
        let err = ro_session
            .execute_dml("DELETE FROM users WHERE id = 1", &[])
            .await
            .unwrap_err();
        assert_eq!(err.category, ErrorCategory::PermissionDenied);
    }
}
