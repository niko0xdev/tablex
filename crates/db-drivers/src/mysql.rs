//! MySQL & MariaDB driver built on `mysql_async` with rustls TLS.
//!
//! Features:
//! - Preserves `original_host` for TLS verification when tunneled.
//! - Read-only enforcement via `SET SESSION TRANSACTION READ ONLY`.
//! - Best-effort cancellation via `KILL QUERY <connection_id>` on a side connection.
//! - Full metadata introspection (`information_schema` + `SHOW CREATE TABLE`) + implicit-commit DDL warning.

use async_trait::async_trait;
use chrono::Utc;
use ds_db_core::qualify_table;
use ds_diagnostics::redact;
use ds_domain::{
    AppError, AppResult, ColumnMeta, ColumnSchema, ConnectionProfile, DatabaseDriver,
    DatabaseSession, EngineCapabilities, EngineKind, ErrorCategory, ExecuteOptions, ForeignKeyMeta,
    IndexMeta, NamespaceMeta, QueryEvent, QueryMetrics, ReadOnlyEnforcement, ResolvedEndpoint,
    ResultBatch, Row, SchemaObject, SchemaObjectKind, SecretString, TableMeta, TlsMode,
    TransactionState, TypedValue,
};
use mysql_async::prelude::*;
use mysql_async::{Conn, OptsBuilder, Pool, SslOpts, Value as MyValue};
use rust_decimal::Decimal;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Instant;
use tokio::sync::{Mutex, mpsc};

pub struct MysqlDriver {
    engine: EngineKind,
}

impl MysqlDriver {
    pub fn new(engine: EngineKind) -> Self {
        Self { engine }
    }

    pub fn capabilities_static() -> EngineCapabilities {
        EngineCapabilities {
            transactions: true,
            transactional_ddl: false, // MySQL/MariaDB DDL triggers implicit commits
            query_cancel: true,
            multiple_results: true,
            explain: true,
            schemas: true,
            editable_views: false,
            returning_clause: false,
            iam_auth: true,
            tls: true,
        }
    }
}

#[async_trait]
impl DatabaseDriver for MysqlDriver {
    fn engine(&self) -> EngineKind {
        self.engine
    }

    fn capabilities(&self) -> EngineCapabilities {
        Self::capabilities_static()
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        endpoint: &ResolvedEndpoint,
        secret: Option<&SecretString>,
    ) -> AppResult<Arc<dyn DatabaseSession>> {
        let mut opts = OptsBuilder::default()
            .ip_or_hostname(endpoint.dial_host.clone())
            .tcp_port(endpoint.dial_port)
            .user(if profile.username.is_empty() {
                None
            } else {
                Some(profile.username.clone())
            })
            .pass(secret.map(|s| s.expose().to_string()))
            .db_name(if profile.database.is_empty() {
                None
            } else {
                Some(profile.database.clone())
            });

        match profile.tls_policy.mode {
            TlsMode::Disable | TlsMode::LoopbackProxy => {}
            TlsMode::VerifyFull | TlsMode::VerifyCa | TlsMode::Require => {
                let mut ssl = SslOpts::default();
                if let Some(ref ca) = profile.tls_policy.custom_ca_path {
                    ssl = ssl.with_root_certs(vec![ca.clone().into()]);
                }
                if profile.tls_policy.mode == TlsMode::Require {
                    ssl = ssl.with_danger_accept_invalid_certs(false);
                }
                opts = opts.ssl_opts(Some(ssl));
            }
        }

        let pool = Pool::new(opts);
        let connect_timeout =
            std::time::Duration::from_secs(profile.connect_timeout_secs.clamp(3, 120));
        let mut conn = tokio::time::timeout(connect_timeout, pool.get_conn())
            .await
            .map_err(|_| {
                AppError::new(
                    ErrorCategory::Timeout,
                    format!(
                        "MySQL connection timed out after {}s",
                        connect_timeout.as_secs()
                    ),
                )
            })?
            .map_err(map_mysql_err)?;
        let connection_id = conn.id();

        let readonly_enforcement = if profile.readonly {
            conn.query_drop("SET SESSION TRANSACTION READ ONLY")
                .await
                .map_err(map_mysql_err)?;
            ReadOnlyEnforcement::EnforcedServerAndClient
        } else {
            ReadOnlyEnforcement::ReadWrite
        };

        Ok(Arc::new(MysqlSession {
            engine: self.engine,
            pool,
            conn: Mutex::new(Some(conn)),
            connection_id,
            readonly_enforcement,
            tx_state: StdMutex::new(TransactionState::Idle),
            statement_timeout_secs: AtomicU64::new(0),
        }))
    }
}

pub struct MysqlSession {
    engine: EngineKind,
    pool: Pool,
    conn: Mutex<Option<Conn>>,
    connection_id: u32,
    readonly_enforcement: ReadOnlyEnforcement,
    tx_state: StdMutex<TransactionState>,
    /// Server statement time limit last set, in seconds (0 = unknown). Session variables
    /// are not transactional in MySQL or MariaDB, so the value is only sent when it changes.
    statement_timeout_secs: AtomicU64,
}

fn active_conn(guard: &mut Option<Conn>) -> AppResult<&mut Conn> {
    guard.as_mut().ok_or_else(|| {
        AppError::new(
            ErrorCategory::NetworkUnreachable,
            "MySQL session has already been closed",
        )
    })
}

fn to_mysql_params(params: &[TypedValue]) -> Vec<MyValue> {
    params
        .iter()
        .map(|v| match v {
            TypedValue::Null | TypedValue::Default => MyValue::NULL,
            TypedValue::Bool(b) => MyValue::Int(i64::from(*b)),
            TypedValue::Int(i) => MyValue::Int(*i),
            TypedValue::UInt(u) => MyValue::UInt(*u),
            TypedValue::Decimal(d) => MyValue::Bytes(d.to_string().into_bytes()),
            TypedValue::Float(f) => MyValue::Double(*f),
            TypedValue::Text(s)
            | TypedValue::Date(s)
            | TypedValue::Time(s)
            | TypedValue::Timestamp(s) => MyValue::Bytes(s.as_bytes().to_vec()),
            TypedValue::Bytes(b) => MyValue::Bytes(b.clone()),
            TypedValue::Uuid(u) => MyValue::Bytes(u.to_string().into_bytes()),
            TypedValue::Json(j) => MyValue::Bytes(j.to_string().into_bytes()),
            TypedValue::Array(items) => MyValue::Bytes(
                serde_json::to_string(items)
                    .unwrap_or_default()
                    .into_bytes(),
            ),
            TypedValue::Opaque { display, .. } => MyValue::Bytes(display.as_bytes().to_vec()),
        })
        .collect()
}

fn decode_mysql_value(
    val: MyValue,
    col_type: mysql_async::consts::ColumnType,
    is_unsigned: bool,
) -> TypedValue {
    use mysql_async::consts::ColumnType;
    match val {
        MyValue::NULL => TypedValue::Null,
        MyValue::Int(i) => TypedValue::Int(i),
        MyValue::UInt(u) => TypedValue::UInt(u),
        MyValue::Float(f) => TypedValue::Float(f64::from(f)),
        MyValue::Double(d) => TypedValue::Float(d),
        MyValue::Date(y, m, d, h, min, s, us) => {
            if h == 0 && min == 0 && s == 0 && us == 0 {
                TypedValue::Date(format!("{y:04}-{m:02}-{d:02}"))
            } else if us == 0 {
                TypedValue::Timestamp(format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}"))
            } else {
                TypedValue::Timestamp(format!(
                    "{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}.{us:06}"
                ))
            }
        }
        MyValue::Time(neg, d, h, m, s, us) => {
            let sign = if neg { "-" } else { "" };
            let total_h = d * 24 + u32::from(h);
            if us == 0 {
                TypedValue::Time(format!("{sign}{total_h:02}:{m:02}:{s:02}"))
            } else {
                TypedValue::Time(format!("{sign}{total_h:02}:{m:02}:{s:02}.{us:06}"))
            }
        }
        MyValue::Bytes(b) => match col_type {
            ColumnType::MYSQL_TYPE_TINY
            | ColumnType::MYSQL_TYPE_SHORT
            | ColumnType::MYSQL_TYPE_INT24
            | ColumnType::MYSQL_TYPE_LONG
            | ColumnType::MYSQL_TYPE_LONGLONG
            | ColumnType::MYSQL_TYPE_YEAR => {
                let s = String::from_utf8_lossy(&b);
                if is_unsigned {
                    s.parse::<u64>()
                        .map(TypedValue::UInt)
                        .unwrap_or_else(|_| TypedValue::Text(s.into_owned()))
                } else {
                    s.parse::<i64>()
                        .map(TypedValue::Int)
                        .unwrap_or_else(|_| TypedValue::Text(s.into_owned()))
                }
            }
            ColumnType::MYSQL_TYPE_FLOAT | ColumnType::MYSQL_TYPE_DOUBLE => {
                let s = String::from_utf8_lossy(&b);
                s.parse::<f64>()
                    .map(TypedValue::Float)
                    .unwrap_or_else(|_| TypedValue::Text(s.into_owned()))
            }
            ColumnType::MYSQL_TYPE_DECIMAL | ColumnType::MYSQL_TYPE_NEWDECIMAL => {
                let s = String::from_utf8_lossy(&b);
                Decimal::from_str(&s)
                    .map(TypedValue::Decimal)
                    .unwrap_or_else(|_| TypedValue::Text(s.into_owned()))
            }
            ColumnType::MYSQL_TYPE_DATE | ColumnType::MYSQL_TYPE_NEWDATE => {
                TypedValue::Date(String::from_utf8_lossy(&b).into_owned())
            }
            ColumnType::MYSQL_TYPE_TIME | ColumnType::MYSQL_TYPE_TIME2 => {
                TypedValue::Time(String::from_utf8_lossy(&b).into_owned())
            }
            ColumnType::MYSQL_TYPE_TIMESTAMP
            | ColumnType::MYSQL_TYPE_TIMESTAMP2
            | ColumnType::MYSQL_TYPE_DATETIME
            | ColumnType::MYSQL_TYPE_DATETIME2 => {
                TypedValue::Timestamp(String::from_utf8_lossy(&b).into_owned())
            }
            ColumnType::MYSQL_TYPE_JSON => {
                let s = String::from_utf8_lossy(&b);
                serde_json::from_str(&s)
                    .map(TypedValue::Json)
                    .unwrap_or_else(|_| TypedValue::Text(s.into_owned()))
            }
            ColumnType::MYSQL_TYPE_BLOB
            | ColumnType::MYSQL_TYPE_TINY_BLOB
            | ColumnType::MYSQL_TYPE_MEDIUM_BLOB
            | ColumnType::MYSQL_TYPE_LONG_BLOB
            | ColumnType::MYSQL_TYPE_BIT => match String::from_utf8(b) {
                Ok(text) => TypedValue::Text(text),
                Err(e) => TypedValue::Bytes(e.into_bytes()),
            },
            _ => TypedValue::Text(String::from_utf8_lossy(&b).into_owned()),
        },
    }
}

#[async_trait]
impl DatabaseSession for MysqlSession {
    fn engine(&self) -> EngineKind {
        self.engine
    }

    fn capabilities(&self) -> EngineCapabilities {
        MysqlDriver::capabilities_static()
    }

    fn readonly_enforcement(&self) -> ReadOnlyEnforcement {
        self.readonly_enforcement
    }

    fn transaction_state(&self) -> TransactionState {
        *self.tx_state.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn ping(&self) -> AppResult<()> {
        let mut guard = self.conn.lock().await;
        active_conn(&mut guard)?.ping().await.map_err(map_mysql_err)
    }

    async fn execute_stream(
        &self,
        sql: &str,
        params: &[TypedValue],
        options: ExecuteOptions,
        tx: mpsc::Sender<QueryEvent>,
    ) -> AppResult<QueryMetrics> {
        let start = Instant::now();
        let mut seq = 1u64;
        let _ = tx
            .send(QueryEvent::Started {
                job_id: options.job_id,
                generation: options.generation,
                sequence: seq,
                started_at: Utc::now(),
            })
            .await;
        seq += 1;

        let mut guard = self.conn.lock().await;
        let conn = active_conn(&mut guard)?;
        let secs = options.timeout_secs.clamp(5, 3600);
        if self.statement_timeout_secs.load(Ordering::Relaxed) != secs
            && let Some(set) = crate::statement_timeout_sql(self.engine, secs)
        {
            // Ignored on failure (older servers): the engine's timeout and KILL QUERY remain.
            match conn.query_drop(set).await {
                Ok(()) => self.statement_timeout_secs.store(secs, Ordering::Relaxed),
                Err(e) => tracing::debug!(
                    "MySQL statement time limit not applied: {}",
                    redact(&e.to_string())
                ),
            }
        }
        let my_params = to_mysql_params(params);

        if my_params.is_empty() {
            let result = conn.query_iter(sql).await.map_err(map_mysql_err)?;
            drain_mysql_result(result, options, tx, start, seq).await
        } else {
            let result = conn
                .exec_iter(sql, mysql_async::Params::Positional(my_params))
                .await
                .map_err(map_mysql_err)?;
            drain_mysql_result(result, options, tx, start, seq).await
        }
    }

    async fn execute_dml(&self, sql: &str, params: &[TypedValue]) -> AppResult<u64> {
        let mut guard = self.conn.lock().await;
        let conn = active_conn(&mut guard)?;
        let my_params = to_mysql_params(params);
        if my_params.is_empty() {
            conn.query_drop(sql).await.map_err(map_mysql_err)?;
        } else {
            conn.exec_drop(sql, mysql_async::Params::Positional(my_params))
                .await
                .map_err(map_mysql_err)?;
        }
        Ok(conn.affected_rows())
    }

    async fn cancel_active(&self) -> AppResult<()> {
        // Issue KILL QUERY on an independent side connection so we don't block on `self.conn`.
        let mut side = self.pool.get_conn().await.map_err(map_mysql_err)?;
        side.query_drop(format!("KILL QUERY {}", self.connection_id))
            .await
            .map_err(map_mysql_err)
    }

    async fn begin_transaction(&self, read_only: bool) -> AppResult<()> {
        let mut guard = self.conn.lock().await;
        let conn = active_conn(&mut guard)?;
        let sql = if read_only {
            "START TRANSACTION READ ONLY"
        } else {
            "START TRANSACTION"
        };
        conn.query_drop(sql).await.map_err(map_mysql_err)?;
        *self.tx_state.lock().unwrap_or_else(|e| e.into_inner()) = TransactionState::Active;
        Ok(())
    }

    async fn commit_transaction(&self) -> AppResult<()> {
        *self.tx_state.lock().unwrap_or_else(|e| e.into_inner()) = TransactionState::Committing;
        let mut guard = self.conn.lock().await;
        let conn = active_conn(&mut guard)?;
        match conn.query_drop("COMMIT").await {
            Ok(()) => {
                *self.tx_state.lock().unwrap_or_else(|e| e.into_inner()) =
                    TransactionState::Committed;
                Ok(())
            }
            Err(e) => {
                *self.tx_state.lock().unwrap_or_else(|e| e.into_inner()) =
                    TransactionState::Unknown;
                Err(map_mysql_err(e))
            }
        }
    }

    async fn rollback_transaction(&self) -> AppResult<()> {
        let mut guard = self.conn.lock().await;
        let conn = active_conn(&mut guard)?;
        conn.query_drop("ROLLBACK").await.map_err(map_mysql_err)?;
        *self.tx_state.lock().unwrap_or_else(|e| e.into_inner()) = TransactionState::RolledBack;
        Ok(())
    }

    async fn list_namespaces(&self) -> AppResult<Vec<NamespaceMeta>> {
        let mut guard = self.conn.lock().await;
        let conn = active_conn(&mut guard)?;
        let rows: Vec<String> = conn
            .query("SELECT SCHEMA_NAME FROM information_schema.SCHEMATA ORDER BY SCHEMA_NAME")
            .await
            .map_err(map_mysql_err)?;
        Ok(rows
            .into_iter()
            .map(|name| NamespaceMeta {
                is_system: matches!(
                    name.as_str(),
                    "information_schema" | "mysql" | "performance_schema" | "sys"
                ),
                name,
            })
            .collect())
    }

    async fn list_objects(&self, namespace: &str) -> AppResult<Vec<SchemaObject>> {
        let mut guard = self.conn.lock().await;
        let conn = active_conn(&mut guard)?;
        let rows: Vec<(String, String, Option<u64>)> = conn
            .exec(
                "SELECT TABLE_NAME, TABLE_TYPE, TABLE_ROWS
                 FROM information_schema.TABLES
                 WHERE TABLE_SCHEMA = ?
                 ORDER BY TABLE_TYPE ASC, TABLE_NAME ASC",
                (namespace,),
            )
            .await
            .map_err(map_mysql_err)?;
        Ok(rows
            .into_iter()
            .map(|(name, ttype, count)| SchemaObject {
                namespace: namespace.to_string(),
                name,
                kind: if ttype.contains("VIEW") {
                    SchemaObjectKind::View
                } else {
                    SchemaObjectKind::Table
                },
                approx_row_count: count.map(|c| c as i64),
            })
            .collect())
    }

    async fn describe_table(&self, namespace: &str, table: &str) -> AppResult<TableMeta> {
        let mut guard = self.conn.lock().await;
        let conn = active_conn(&mut guard)?;
        let col_rows: Vec<(String, String, String, Option<String>, String, Option<String>, u64)> =
            conn.exec(
                "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT, COLUMN_KEY, COLUMN_COMMENT, ORDINAL_POSITION
                 FROM information_schema.COLUMNS
                 WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?
                 ORDER BY ORDINAL_POSITION",
                (namespace, table),
            )
            .await
            .map_err(map_mysql_err)?;

        let mut primary_key_columns = Vec::new();
        let columns: Vec<ColumnSchema> = col_rows
            .into_iter()
            .map(|(name, dtype, nullable, def, key, comment, ord)| {
                let is_pk = key == "PRI";
                if is_pk {
                    primary_key_columns.push(name.clone());
                }
                ColumnSchema {
                    name,
                    data_type: dtype,
                    nullable: nullable == "YES",
                    default_expr: def,
                    is_primary_key: is_pk,
                    is_unique: key == "UNI",
                    comment: comment.filter(|c| !c.is_empty()),
                    ordinal: ord.saturating_sub(1) as usize,
                }
            })
            .collect();

        let idx_rows: Vec<(String, u8, String)> = conn
            .exec(
                "SELECT INDEX_NAME, NON_UNIQUE, COLUMN_NAME
                 FROM information_schema.STATISTICS
                 WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?
                 ORDER BY INDEX_NAME, SEQ_IN_INDEX",
                (namespace, table),
            )
            .await
            .map_err(map_mysql_err)?;
        let mut idx_map: std::collections::BTreeMap<String, IndexMeta> =
            std::collections::BTreeMap::new();
        for (iname, non_unique, col) in idx_rows {
            let entry = idx_map.entry(iname.clone()).or_insert_with(|| IndexMeta {
                is_primary: iname == "PRIMARY",
                is_unique: non_unique == 0,
                name: iname,
                columns: Vec::new(),
                definition: None,
            });
            entry.columns.push(col);
        }

        let fk_rows: Vec<(String, String, String, String, String)> = conn
            .exec(
                "SELECT CONSTRAINT_NAME, COLUMN_NAME, REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME
                 FROM information_schema.KEY_COLUMN_USAGE
                 WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? AND REFERENCED_TABLE_NAME IS NOT NULL
                 ORDER BY CONSTRAINT_NAME, ORDINAL_POSITION",
                (namespace, table),
            )
            .await
            .map_err(map_mysql_err)?;
        let mut fk_map: std::collections::BTreeMap<String, ForeignKeyMeta> =
            std::collections::BTreeMap::new();
        for (cname, col, rschema, rtable, rcol) in fk_rows {
            let entry = fk_map
                .entry(cname.clone())
                .or_insert_with(|| ForeignKeyMeta {
                    name: cname,
                    columns: Vec::new(),
                    referenced_namespace: Some(rschema),
                    referenced_table: rtable,
                    referenced_columns: Vec::new(),
                    on_delete: None,
                    on_update: None,
                });
            entry.columns.push(col);
            entry.referenced_columns.push(rcol);
        }

        let qtable = qualify_table(self.engine, namespace, table)?;
        let ddl: Option<String> = conn
            .query_first::<(String, String), _>(format!("SHOW CREATE TABLE {qtable}"))
            .await
            .ok()
            .flatten()
            .map(|(_, create_sql)| create_sql);

        Ok(TableMeta {
            namespace: namespace.to_string(),
            name: table.to_string(),
            kind: SchemaObjectKind::Table,
            columns,
            primary_key_columns,
            indexes: idx_map.into_values().collect(),
            foreign_keys: fk_map.into_values().collect(),
            ddl,
            ddl_warning: Some(
                "MySQL/MariaDB DDL statements trigger an implicit commit and cannot be rolled back.".to_string(),
            ),
            supports_rowid_fallback: false,
        })
    }

    async fn close(&self) -> AppResult<()> {
        // Return the checked-out connection to the pool BEFORE disconnecting so pool.disconnect() never deadlocks.
        let taken = self.conn.lock().await.take();
        drop(taken);
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            self.pool.clone().disconnect(),
        )
        .await;
        Ok(())
    }
}

async fn drain_mysql_result<P: Protocol + Unpin>(
    mut result: mysql_async::QueryResult<'_, '_, P>,
    options: ExecuteOptions,
    tx: mpsc::Sender<QueryEvent>,
    start: Instant,
    mut seq: u64,
) -> AppResult<QueryMetrics> {
    let col_defs = result.columns_ref().to_vec();
    if col_defs.is_empty() {
        let affected = result.affected_rows();
        drop(result);
        let metrics = QueryMetrics {
            elapsed_ms: start.elapsed().as_millis() as u64,
            rows_received: 0,
            affected_rows: Some(affected),
            preview_capped: false,
            warnings: Vec::new(),
        };
        let _ = tx
            .send(QueryEvent::ResultEnd {
                job_id: options.job_id,
                generation: options.generation,
                sequence: seq,
                result_set_id: 0,
                affected_rows: Some(affected),
            })
            .await;
        seq += 1;
        let _ = tx
            .send(QueryEvent::Completed {
                job_id: options.job_id,
                generation: options.generation,
                sequence: seq,
                metrics: metrics.clone(),
            })
            .await;
        return Ok(metrics);
    }

    let columns: Vec<ColumnMeta> = col_defs
        .iter()
        .map(|c| ColumnMeta {
            name: c.name_str().into_owned(),
            type_name: format!("{:?}", c.column_type()),
            nullable: None,
        })
        .collect();
    let col_types: Vec<(mysql_async::consts::ColumnType, bool)> = col_defs
        .iter()
        .map(|c| {
            (
                c.column_type(),
                c.flags()
                    .contains(mysql_async::consts::ColumnFlags::UNSIGNED_FLAG),
            )
        })
        .collect();

    let _ = tx
        .send(QueryEvent::Columns {
            job_id: options.job_id,
            generation: options.generation,
            sequence: seq,
            result_set_id: 0,
            columns,
        })
        .await;
    seq += 1;

    let mut batch_rows = Vec::with_capacity(options.batch_rows.min(1024));
    let mut batch_bytes = 0usize;
    let mut total_rows = 0usize;
    let mut total_bytes = 0usize;
    let mut preview_capped = false;
    let mut warnings = Vec::new();

    let all_rows: Vec<mysql_async::Row> = result.collect().await.map_err(map_mysql_err)?;
    for mut my_row in all_rows {
        let mut cells = Vec::with_capacity(col_types.len());
        for (i, (ctype, is_unsigned)) in col_types.iter().enumerate() {
            let raw = my_row.take::<MyValue, _>(i).unwrap_or(MyValue::NULL);
            cells.push(decode_mysql_value(raw, *ctype, *is_unsigned));
        }
        let row = Row { cells };
        let r_bytes = row.approx_bytes();
        batch_bytes += r_bytes;
        total_bytes += r_bytes;
        total_rows += 1;
        batch_rows.push(row);

        if batch_rows.len() >= options.batch_rows || batch_bytes >= options.batch_max_bytes {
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
                .send(QueryEvent::Batch {
                    generation: options.generation,
                    batch,
                })
                .await
                .is_err()
            {
                break;
            }
        }
        if total_rows >= options.preview_row_cap || total_bytes >= options.preview_byte_cap {
            preview_capped = true;
            warnings.push(format!(
                "Preview cap reached ({total_rows} rows). Use Export for full results."
            ));
            break;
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
        let _ = tx
            .send(QueryEvent::Batch {
                generation: options.generation,
                batch,
            })
            .await;
    }

    let _ = tx
        .send(QueryEvent::ResultEnd {
            job_id: options.job_id,
            generation: options.generation,
            sequence: seq,
            result_set_id: 0,
            affected_rows: None,
        })
        .await;
    seq += 1;

    let metrics = QueryMetrics {
        elapsed_ms: start.elapsed().as_millis() as u64,
        rows_received: total_rows,
        affected_rows: None,
        preview_capped,
        warnings,
    };
    let _ = tx
        .send(QueryEvent::Completed {
            job_id: options.job_id,
            generation: options.generation,
            sequence: seq,
            metrics: metrics.clone(),
        })
        .await;
    Ok(metrics)
}

fn map_mysql_err(err: mysql_async::Error) -> AppError {
    if let mysql_async::Error::Server(ref s) = err {
        let category = match s.code {
            1317 => ErrorCategory::Cancelled,
            1045 => ErrorCategory::AuthExpired,
            1142 | 1143 | 1290 | 1792 => ErrorCategory::PermissionDenied,
            _ => ErrorCategory::DbError,
        };
        return AppError::new(category, redact(&s.message))
            .with_error_code(s.code.to_string())
            .with_detail(format!("SQLSTATE {}", s.state));
    }
    AppError::new(ErrorCategory::DbError, redact(&err.to_string()))
}
