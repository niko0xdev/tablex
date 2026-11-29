//! PostgreSQL driver built on `tokio-postgres` + strict `tokio-postgres-rustls`.
//!
//! Features:
//! - Preserves `original_host` for TLS SNI verification even when dialed through loopback tunnels.
//! - Real protocol-level cancellation (`CancelToken`).
//! - Server-side read-only enforcement (`SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY`).
//! - Bounded streaming (`query_raw`), lossless `Decimal`/`Uuid`/`Json`/`Bytea` decoding.
//! - Honest `TransactionState::Unknown` when connection drops mid-commit.

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use ds_db_core::synthesize_table_ddl;
use ds_diagnostics::redact;
use ds_domain::{
    AppError, AppResult, ColumnMeta, ColumnSchema, ConnectionProfile, DatabaseDriver,
    DatabaseSession, EngineCapabilities, EngineKind, ErrorCategory, ExecuteOptions, ForeignKeyMeta,
    IndexMeta, NamespaceMeta, QueryEvent, QueryMetrics, ReadOnlyEnforcement, ResolvedEndpoint,
    ResultBatch, Row, SchemaObject, SchemaObjectKind, SecretString, TableMeta, TlsMode,
    TransactionState, TypedValue,
};
use ds_transport::build_rustls_client_config;
use futures::StreamExt;
use rust_decimal::Decimal;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_postgres::types::{ToSql, Type};
use tokio_postgres::{CancelToken, Client, Config, NoTls};
use tokio_postgres_rustls::MakeRustlsConnect;
use uuid::Uuid;

pub struct PostgresDriver;

impl PostgresDriver {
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
            iam_auth: true,
            tls: true,
        }
    }
}

#[async_trait]
impl DatabaseDriver for PostgresDriver {
    fn engine(&self) -> EngineKind {
        EngineKind::Postgres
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
        let mut cfg = Config::new();
        cfg.host(&endpoint.dial_host);
        cfg.port(endpoint.dial_port);
        cfg.user(&profile.username);
        if !profile.database.is_empty() {
            cfg.dbname(&profile.database);
        }
        if let Some(pw) = secret {
            cfg.password(pw.expose());
        }
        cfg.connect_timeout(Duration::from_secs(
            profile.connect_timeout_secs.clamp(3, 120),
        ));
        cfg.application_name("Database Studio");

        let client = match profile.tls_policy.mode {
            TlsMode::Disable | TlsMode::LoopbackProxy => {
                let (client, connection) = cfg.connect(NoTls).await.map_err(map_pg_err)?;
                tokio::spawn(async move {
                    if let Err(e) = connection.await {
                        tracing::warn!("PostgreSQL connection ended: {}", redact(&e.to_string()));
                    }
                });
                client
            }
            TlsMode::VerifyFull | TlsMode::VerifyCa | TlsMode::Require => {
                let rustls_cfg = build_rustls_client_config(&profile.tls_policy)?;
                let tls = MakeRustlsConnect::new((*rustls_cfg).clone());
                // Preserve original destination hostname for TLS SNI even when dialing 127.0.0.1!
                if endpoint.dial_host != endpoint.original_host {
                    let sni_host = profile
                        .tls_policy
                        .server_name_override
                        .as_deref()
                        .unwrap_or(&endpoint.original_host);
                    let tcp = tokio::time::timeout(
                        Duration::from_secs(profile.connect_timeout_secs.clamp(3, 120)),
                        tokio::net::TcpStream::connect((
                            endpoint.dial_host.as_str(),
                            endpoint.dial_port,
                        )),
                    )
                    .await
                    .map_err(|_| {
                        AppError::new(
                            ErrorCategory::Timeout,
                            "Timed out connecting to PostgreSQL tunnel endpoint",
                        )
                    })?
                    .map_err(|e| {
                        AppError::new(
                            ErrorCategory::NetworkUnreachable,
                            format!("TCP connect failed: {e}"),
                        )
                    })?;

                    let server_name = rustls::pki_types::ServerName::try_from(sni_host.to_string())
                        .map_err(|_| {
                            AppError::new(
                                ErrorCategory::Tls,
                                format!("Invalid TLS server hostname: {sni_host}"),
                            )
                        })?;
                    let connector = tokio_rustls::TlsConnector::from(rustls_cfg);
                    let tls_stream = connector.connect(server_name, tcp).await.map_err(|e| {
                        AppError::new(
                            ErrorCategory::Tls,
                            format!(
                                "TLS handshake failed verifying original hostname '{sni_host}': {e}"
                            ),
                        )
                        .with_remediation(
                            "Verify certificate chain, custom CA bundle, and destination hostname.",
                        )
                    })?;

                    let (client, connection) = cfg
                        .connect_raw(tls_stream, NoTls)
                        .await
                        .map_err(map_pg_err)?;
                    tokio::spawn(async move {
                        if let Err(e) = connection.await {
                            tracing::warn!(
                                "PostgreSQL tunneled TLS connection ended: {}",
                                redact(&e.to_string())
                            );
                        }
                    });
                    client
                } else {
                    let (client, connection) = cfg.connect(tls).await.map_err(map_pg_err)?;
                    tokio::spawn(async move {
                        if let Err(e) = connection.await {
                            tracing::warn!(
                                "PostgreSQL TLS connection ended: {}",
                                redact(&e.to_string())
                            );
                        }
                    });
                    client
                }
            }
        };

        let readonly_enforcement = if profile.readonly {
            client
                .batch_execute("SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY;")
                .await
                .map_err(map_pg_err)?;
            ReadOnlyEnforcement::EnforcedServerAndClient
        } else {
            ReadOnlyEnforcement::ReadWrite
        };

        let cancel_token = client.cancel_token();
        Ok(Arc::new(PostgresSession {
            client,
            cancel_token,
            readonly_enforcement,
            tls_policy: profile.tls_policy.clone(),
            tx_state: Mutex::new(TransactionState::Idle),
            statement_gate: crate::StatementTimeoutGate::new(),
        }))
    }
}

pub struct PostgresSession {
    client: Client,
    cancel_token: CancelToken,
    readonly_enforcement: ReadOnlyEnforcement,
    tls_policy: ds_domain::TlsPolicy,
    tx_state: Mutex<TransactionState>,
    /// Serialises `SET statement_timeout` with the statement it governs (see
    /// [`crate::StatementTimeoutGate`]).
    statement_gate: crate::StatementTimeoutGate,
}

impl PostgresSession {
    /// Waits for the session and sets the server-side statement timeout for the next
    /// statement. The returned guard must be held until that statement has been sent, so a
    /// concurrent statement's `SET` cannot land in between. Failure (for example in an
    /// aborted transaction) is ignored: the engine's own timeout and cancel still apply.
    ///
    /// `statement_timeout` is a session setting: behind a transaction-pooling proxy such as
    /// PgBouncer it can leak to another client's statement on the same server connection.
    async fn enter_statement(&self, timeout_secs: u64) -> tokio::sync::MutexGuard<'_, u64> {
        let secs = timeout_secs.clamp(5, 3600);
        let in_transaction = self.transaction_state() != TransactionState::Idle;
        self.statement_gate
            .enter(secs, in_transaction, move || async move {
                let Some(sql) = crate::statement_timeout_sql(EngineKind::Postgres, secs) else {
                    return false;
                };
                match self.client.batch_execute(&sql).await {
                    Ok(()) => true,
                    Err(e) => {
                        tracing::debug!(
                            "PostgreSQL statement_timeout not applied: {}",
                            redact(&e.to_string())
                        );
                        false
                    }
                }
            })
            .await
    }
}

fn to_pg_params(params: &[TypedValue]) -> Vec<Box<dyn ToSql + Sync + Send>> {
    params
        .iter()
        .map(|v| -> Box<dyn ToSql + Sync + Send> {
            match v {
                TypedValue::Null | TypedValue::Default => Box::new(Option::<String>::None),
                TypedValue::Bool(b) => Box::new(*b),
                TypedValue::Int(i) => Box::new(*i),
                TypedValue::UInt(u) => Box::new(Decimal::from(*u)),
                TypedValue::Decimal(d) => Box::new(*d),
                TypedValue::Float(f) => Box::new(*f),
                TypedValue::Text(s)
                | TypedValue::Date(s)
                | TypedValue::Time(s)
                | TypedValue::Timestamp(s) => Box::new(s.clone()),
                TypedValue::Bytes(b) => Box::new(b.clone()),
                TypedValue::Uuid(u) => Box::new(*u),
                TypedValue::Json(j) => Box::new(j.clone()),
                TypedValue::Array(items) => {
                    Box::new(serde_json::to_string(items).unwrap_or_default())
                }
                TypedValue::Opaque { display, .. } => Box::new(display.clone()),
            }
        })
        .collect()
}

fn decode_pg_cell(row: &tokio_postgres::Row, idx: usize) -> TypedValue {
    let col = &row.columns()[idx];
    let ty = col.type_();

    match *ty {
        Type::BOOL => row
            .try_get::<_, Option<bool>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, TypedValue::Bool),
        Type::INT2 => row
            .try_get::<_, Option<i16>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, |v| TypedValue::Int(i64::from(v))),
        Type::INT4 => row
            .try_get::<_, Option<i32>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, |v| TypedValue::Int(i64::from(v))),
        Type::INT8 => row
            .try_get::<_, Option<i64>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, TypedValue::Int),
        Type::FLOAT4 => row
            .try_get::<_, Option<f32>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, |v| TypedValue::Float(f64::from(v))),
        Type::FLOAT8 => row
            .try_get::<_, Option<f64>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, TypedValue::Float),
        Type::NUMERIC => row
            .try_get::<_, Option<Decimal>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, TypedValue::Decimal),
        Type::UUID => row
            .try_get::<_, Option<Uuid>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, TypedValue::Uuid),
        Type::JSON | Type::JSONB => row
            .try_get::<_, Option<serde_json::Value>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, TypedValue::Json),
        Type::BYTEA => row
            .try_get::<_, Option<Vec<u8>>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, TypedValue::Bytes),
        Type::DATE => row
            .try_get::<_, Option<NaiveDate>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, |d| TypedValue::Date(d.to_string())),
        Type::TIME => row
            .try_get::<_, Option<NaiveTime>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, |t| TypedValue::Time(t.to_string())),
        Type::TIMESTAMP => row
            .try_get::<_, Option<NaiveDateTime>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, |ts| TypedValue::Timestamp(ts.to_string())),
        Type::TIMESTAMPTZ => row
            .try_get::<_, Option<DateTime<Utc>>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, |ts| {
                TypedValue::Timestamp(ts.to_rfc3339())
            }),
        Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::UNKNOWN => row
            .try_get::<_, Option<String>>(idx)
            .ok()
            .flatten()
            .map_or(TypedValue::Null, TypedValue::Text),
        _ => match row.try_get::<_, Option<String>>(idx) {
            Ok(Some(s)) => TypedValue::Text(s),
            Ok(None) => TypedValue::Null,
            Err(_) => TypedValue::Opaque {
                type_name: ty.name().to_string(),
                display: format!("<{}>", ty.name()),
            },
        },
    }
}

#[async_trait]
impl DatabaseSession for PostgresSession {
    fn engine(&self) -> EngineKind {
        EngineKind::Postgres
    }

    fn capabilities(&self) -> EngineCapabilities {
        PostgresDriver::capabilities_static()
    }

    fn readonly_enforcement(&self) -> ReadOnlyEnforcement {
        self.readonly_enforcement
    }

    fn transaction_state(&self) -> TransactionState {
        *self.tx_state.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn ping(&self) -> AppResult<()> {
        self.client
            .query_one("SELECT 1", &[])
            .await
            .map(|_| ())
            .map_err(map_pg_err)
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

        // Held from the SET until the statement has been sent; released before rows stream.
        let gate = self.enter_statement(options.timeout_secs).await;
        let stmt = match self.client.prepare(sql).await {
            Ok(s) => s,
            Err(e) => {
                let err = map_pg_err(e);
                let _ = tx
                    .send(QueryEvent::Failed {
                        job_id: options.job_id,
                        generation: options.generation,
                        sequence: seq,
                        error: err.clone(),
                        partial_rows: 0,
                    })
                    .await;
                return Err(err);
            }
        };

        let boxed = to_pg_params(params);
        let param_refs: Vec<&(dyn ToSql + Sync)> =
            boxed.iter().map(|b| &**b as &(dyn ToSql + Sync)).collect();

        if stmt.columns().is_empty() {
            let affected = match self.client.execute(&stmt, &param_refs).await {
                Ok(n) => n,
                Err(e) => {
                    let err = map_pg_err(e);
                    let _ = tx
                        .send(QueryEvent::Failed {
                            job_id: options.job_id,
                            generation: options.generation,
                            sequence: seq,
                            error: err.clone(),
                            partial_rows: 0,
                        })
                        .await;
                    return Err(err);
                }
            };
            drop(gate);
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

        let columns: Vec<ColumnMeta> = stmt
            .columns()
            .iter()
            .map(|c| ColumnMeta {
                name: c.name().to_string(),
                type_name: c.type_().name().to_string(),
                nullable: None,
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

        let stream = match self
            .client
            .query_raw(&stmt, boxed.iter().map(|b| &**b as &(dyn ToSql + Sync)))
            .await
        {
            Ok(s) => s,
            Err(e) => {
                let err = map_pg_err(e);
                let _ = tx
                    .send(QueryEvent::Failed {
                        job_id: options.job_id,
                        generation: options.generation,
                        sequence: seq,
                        error: err.clone(),
                        partial_rows: 0,
                    })
                    .await;
                return Err(err);
            }
        };
        // The statement has been sent and bound: a later SET cannot affect it.
        drop(gate);
        tokio::pin!(stream);

        let mut batch_rows = Vec::with_capacity(options.batch_rows.min(1024));
        let mut batch_bytes = 0usize;
        let mut total_rows = 0usize;
        let mut total_bytes = 0usize;
        let mut preview_capped = false;
        let mut warnings = Vec::new();

        while let Some(item) = stream.next().await {
            match item {
                Ok(pg_row) => {
                    let cells = (0..pg_row.len())
                        .map(|i| decode_pg_cell(&pg_row, i))
                        .collect();
                    let row = Row { cells };
                    let r_bytes = row.approx_bytes();
                    batch_bytes += r_bytes;
                    total_bytes += r_bytes;
                    total_rows += 1;
                    batch_rows.push(row);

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

                    if total_rows >= options.preview_row_cap
                        || total_bytes >= options.preview_byte_cap
                    {
                        preview_capped = true;
                        warnings.push(format!(
                            "Preview cap reached ({total_rows} rows). Use streaming Export to retrieve all rows."
                        ));
                        break;
                    }
                }
                Err(e) => {
                    let err = map_pg_err(e);
                    if err.category == ErrorCategory::Cancelled {
                        let metrics = QueryMetrics {
                            elapsed_ms: start.elapsed().as_millis() as u64,
                            rows_received: total_rows,
                            affected_rows: None,
                            preview_capped,
                            warnings,
                        };
                        let _ = tx
                            .send(QueryEvent::Cancelled {
                                job_id: options.job_id,
                                generation: options.generation,
                                sequence: seq,
                                metrics: metrics.clone(),
                            })
                            .await;
                        return Ok(metrics);
                    }
                    let _ = tx
                        .send(QueryEvent::Failed {
                            job_id: options.job_id,
                            generation: options.generation,
                            sequence: seq,
                            error: err.clone(),
                            partial_rows: total_rows,
                        })
                        .await;
                    return Err(err);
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

    async fn execute_dml(&self, sql: &str, params: &[TypedValue]) -> AppResult<u64> {
        let boxed = to_pg_params(params);
        let refs: Vec<&(dyn ToSql + Sync)> =
            boxed.iter().map(|b| &**b as &(dyn ToSql + Sync)).collect();
        self.client.execute(sql, &refs).await.map_err(map_pg_err)
    }

    async fn cancel_active(&self) -> AppResult<()> {
        match self.tls_policy.mode {
            TlsMode::Disable | TlsMode::LoopbackProxy => self
                .cancel_token
                .cancel_query(NoTls)
                .await
                .map_err(map_pg_err),
            _ => {
                let cfg = build_rustls_client_config(&self.tls_policy)?;
                let tls = MakeRustlsConnect::new((*cfg).clone());
                self.cancel_token
                    .cancel_query(tls)
                    .await
                    .map_err(map_pg_err)
            }
        }
    }

    async fn begin_transaction(&self, read_only: bool) -> AppResult<()> {
        let sql = if read_only {
            "BEGIN READ ONLY;"
        } else {
            "BEGIN;"
        };
        self.client.batch_execute(sql).await.map_err(map_pg_err)?;
        *self.tx_state.lock().unwrap_or_else(|e| e.into_inner()) = TransactionState::Active;
        Ok(())
    }

    async fn commit_transaction(&self) -> AppResult<()> {
        *self.tx_state.lock().unwrap_or_else(|e| e.into_inner()) = TransactionState::Committing;
        match self.client.batch_execute("COMMIT;").await {
            Ok(()) => {
                *self.tx_state.lock().unwrap_or_else(|e| e.into_inner()) =
                    TransactionState::Committed;
                Ok(())
            }
            Err(e) => {
                if e.is_closed() {
                    *self.tx_state.lock().unwrap_or_else(|e| e.into_inner()) =
                        TransactionState::Unknown;
                    return Err(AppError::new(
                        ErrorCategory::TransactionUnknown,
                        "Connection closed while COMMIT was in flight; transaction outcome is unknown.",
                    )
                    .with_retryable(false)
                    .with_remediation("Reconnect and verify server state before re-applying changes."));
                }
                *self.tx_state.lock().unwrap_or_else(|e| e.into_inner()) = TransactionState::Failed;
                Err(map_pg_err(e))
            }
        }
    }

    async fn rollback_transaction(&self) -> AppResult<()> {
        self.client
            .batch_execute("ROLLBACK;")
            .await
            .map_err(map_pg_err)?;
        *self.tx_state.lock().unwrap_or_else(|e| e.into_inner()) = TransactionState::RolledBack;
        Ok(())
    }

    async fn list_namespaces(&self) -> AppResult<Vec<NamespaceMeta>> {
        let rows = self
            .client
            .query(
                "SELECT nspname FROM pg_catalog.pg_namespace
                 WHERE nspname NOT LIKE 'pg_toast%' AND nspname NOT LIKE 'pg_temp%'
                 ORDER BY (nspname = 'public') DESC, nspname ASC",
                &[],
            )
            .await
            .map_err(map_pg_err)?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let name: String = r.get(0);
                NamespaceMeta {
                    is_system: name == "pg_catalog" || name == "information_schema",
                    name,
                }
            })
            .collect())
    }

    async fn list_objects(&self, namespace: &str) -> AppResult<Vec<SchemaObject>> {
        let rows = self
            .client
            .query(
                "SELECT c.relname, c.relkind::text, c.reltuples::bigint
                 FROM pg_catalog.pg_class c
                 JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                 WHERE n.nspname = $1 AND c.relkind IN ('r', 'p', 'v', 'm')
                 ORDER BY c.relkind ASC, c.relname ASC",
                &[&namespace],
            )
            .await
            .map_err(map_pg_err)?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let name: String = r.get(0);
                let rk: String = r.get(1);
                let approx: i64 = r.get(2);
                let kind = match rk.as_str() {
                    "v" => SchemaObjectKind::View,
                    "m" => SchemaObjectKind::MaterializedView,
                    _ => SchemaObjectKind::Table,
                };
                SchemaObject {
                    namespace: namespace.to_string(),
                    name,
                    kind,
                    approx_row_count: if approx >= 0 { Some(approx) } else { None },
                }
            })
            .collect())
    }

    async fn describe_table(&self, namespace: &str, table: &str) -> AppResult<TableMeta> {
        let col_rows = self
            .client
            .query(
                "SELECT column_name, data_type, is_nullable, column_default, ordinal_position
                 FROM information_schema.columns
                 WHERE table_schema = $1 AND table_name = $2
                 ORDER BY ordinal_position",
                &[&namespace, &table],
            )
            .await
            .map_err(map_pg_err)?;

        let pk_rows = self
            .client
            .query(
                "SELECT a.attname
                 FROM pg_index i
                 JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = ANY(i.indkey)
                 JOIN pg_class c ON c.oid = i.indrelid
                 JOIN pg_namespace n ON n.oid = c.relnamespace
                 WHERE n.nspname = $1 AND c.relname = $2 AND i.indisprimary
                 ORDER BY array_position(i.indkey, a.attnum)",
                &[&namespace, &table],
            )
            .await
            .map_err(map_pg_err)?;
        let primary_key_columns: Vec<String> = pk_rows.into_iter().map(|r| r.get(0)).collect();

        let columns: Vec<ColumnSchema> = col_rows
            .into_iter()
            .map(|r| {
                let name: String = r.get(0);
                let is_pk = primary_key_columns.contains(&name);
                ColumnSchema {
                    name,
                    data_type: r.get(1),
                    nullable: r.get::<_, String>(2) == "YES",
                    default_expr: r.get(3),
                    is_primary_key: is_pk,
                    is_unique: false,
                    comment: None,
                    ordinal: (r.get::<_, i32>(4).max(1) - 1) as usize,
                }
            })
            .collect();

        let idx_rows = self
            .client
            .query(
                "SELECT ic.relname, i.indisunique, i.indisprimary, pg_get_indexdef(i.indexrelid),
                        ARRAY(SELECT a.attname FROM pg_attribute a WHERE a.attrelid = i.indrelid AND a.attnum = ANY(i.indkey))
                 FROM pg_index i
                 JOIN pg_class tc ON tc.oid = i.indrelid
                 JOIN pg_class ic ON ic.oid = i.indexrelid
                 JOIN pg_namespace n ON n.oid = tc.relnamespace
                 WHERE n.nspname = $1 AND tc.relname = $2",
                &[&namespace, &table],
            )
            .await
            .map_err(map_pg_err)?;
        let indexes: Vec<IndexMeta> = idx_rows
            .into_iter()
            .map(|r| IndexMeta {
                name: r.get(0),
                is_unique: r.get(1),
                is_primary: r.get(2),
                definition: r.get(3),
                columns: r.get::<_, Vec<String>>(4),
            })
            .collect();

        let fk_rows = self
            .client
            .query(
                "SELECT tc.constraint_name, kcu.column_name, ccu.table_schema, ccu.table_name, ccu.column_name
                 FROM information_schema.table_constraints tc
                 JOIN information_schema.key_column_usage kcu
                   ON tc.constraint_name = kcu.constraint_name AND tc.table_schema = kcu.table_schema
                 JOIN information_schema.constraint_column_usage ccu
                   ON ccu.constraint_name = tc.constraint_name AND ccu.table_schema = tc.table_schema
                 WHERE tc.constraint_type = 'FOREIGN KEY' AND tc.table_schema = $1 AND tc.table_name = $2",
                &[&namespace, &table],
            )
            .await
            .map_err(map_pg_err)?;
        let mut fk_map: std::collections::BTreeMap<String, ForeignKeyMeta> =
            std::collections::BTreeMap::new();
        for r in fk_rows {
            let cname: String = r.get(0);
            let entry = fk_map
                .entry(cname.clone())
                .or_insert_with(|| ForeignKeyMeta {
                    name: cname,
                    columns: Vec::new(),
                    referenced_namespace: Some(r.get(2)),
                    referenced_table: r.get(3),
                    referenced_columns: Vec::new(),
                    on_delete: None,
                    on_update: None,
                });
            entry.columns.push(r.get(1));
            entry.referenced_columns.push(r.get(4));
        }

        let mut meta = TableMeta {
            namespace: namespace.to_string(),
            name: table.to_string(),
            kind: SchemaObjectKind::Table,
            columns,
            primary_key_columns,
            indexes,
            foreign_keys: fk_map.into_values().collect(),
            ddl: None,
            ddl_warning: None,
            supports_rowid_fallback: false,
        };
        meta.ddl = Some(synthesize_table_ddl(EngineKind::Postgres, &meta));
        Ok(meta)
    }

    async fn close(&self) -> AppResult<()> {
        Ok(())
    }
}

fn map_pg_err(err: tokio_postgres::Error) -> AppError {
    if let Some(db) = err.as_db_error() {
        let code = db.code().code().to_string();
        let category = match code.as_str() {
            "57014" => ErrorCategory::Cancelled,
            "28P01" | "28000" => ErrorCategory::AuthExpired,
            "42501" | "25006" => ErrorCategory::PermissionDenied,
            _ => ErrorCategory::DbError,
        };
        return AppError::new(category, redact(db.message()))
            .with_error_code(code)
            .with_detail(redact(db.detail().unwrap_or_default()));
    }
    let msg = redact(&err.to_string());
    if msg.to_ascii_lowercase().contains("tls") || msg.to_ascii_lowercase().contains("certificate")
    {
        return AppError::new(ErrorCategory::Tls, msg);
    }
    if msg.to_ascii_lowercase().contains("dns") {
        return AppError::new(ErrorCategory::Dns, msg);
    }
    AppError::new(ErrorCategory::DbError, msg)
}
