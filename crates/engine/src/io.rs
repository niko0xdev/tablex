//! Streaming CSV & JSON/NDJSON export (atomic temp file + rename, formula injection guard,
//! bounded memory) and transactional CSV import with preview & validation.

use base64::Engine as _;
use ds_db_core::{placeholder, qualify_table, quote_ident};
use ds_domain::{
    AppError, AppResult, ColumnMeta, ConnectionProfile, DatabaseSession, ErrorCategory,
    ExecuteOptions, QueryEvent, TypedValue,
};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Csv,
    JsonArray,
    Ndjson,
}

#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub format: ExportFormat,
    pub safe_csv_formula_guard: bool,
    pub include_headers: bool,
    pub delimiter: u8,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            format: ExportFormat::Csv,
            safe_csv_formula_guard: true,
            include_headers: true,
            delimiter: b',',
        }
    }
}

#[derive(Debug, Clone)]
pub struct CsvImportPreview {
    pub headers: Vec<String>,
    pub sample_rows: Vec<Vec<String>>,
    pub total_rows_scanned: usize,
    pub row_errors: Vec<String>,
}

#[derive(Default)]
pub struct ImportExportService;

impl ImportExportService {
    pub fn new() -> Self {
        Self
    }

    /// Streams query results directly to a temporary file and atomically renames on completion.
    /// Memory usage stays bounded regardless of total exported row count.
    pub async fn export_query_streaming(
        &self,
        session: &Arc<dyn DatabaseSession>,
        sql: &str,
        params: &[TypedValue],
        dest_path: &Path,
        options: ExportOptions,
    ) -> AppResult<usize> {
        let tmp_path = temp_sibling_path(dest_path);
        let result = self
            .export_inner(session, sql, params, &tmp_path, options)
            .await;

        match result {
            Ok(rows_written) => {
                std::fs::rename(&tmp_path, dest_path).map_err(|e| {
                    let _ = std::fs::remove_file(&tmp_path);
                    AppError::local_storage(format!("Failed to finalize exported file: {e}"))
                })?;
                Ok(rows_written)
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp_path);
                Err(e)
            }
        }
    }

    async fn export_inner(
        &self,
        session: &Arc<dyn DatabaseSession>,
        sql: &str,
        params: &[TypedValue],
        tmp_path: &Path,
        options: ExportOptions,
    ) -> AppResult<usize> {
        let (tx, mut rx) = mpsc::channel(4);
        let exec_opts = ExecuteOptions {
            job_id: Uuid::new_v4(),
            generation: 0,
            batch_rows: 1024,
            batch_max_bytes: 4 * 1024 * 1024,
            preview_row_cap: usize::MAX,
            preview_byte_cap: usize::MAX,
            timeout_secs: 3600,
            source: None,
        };

        let sess = session.clone();
        let sql_owned = sql.to_string();
        let params_owned = params.to_vec();
        let worker = tokio::spawn(async move {
            sess.execute_stream(&sql_owned, &params_owned, exec_opts, tx)
                .await
        });

        let file = File::create(tmp_path).map_err(|e| {
            AppError::local_storage(format!("Failed to create temporary export file: {e}"))
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        }

        let mut rows_written = 0usize;
        let mut columns: Vec<ColumnMeta> = Vec::new();

        match options.format {
            ExportFormat::Csv => {
                let mut wtr = csv::WriterBuilder::new()
                    .delimiter(options.delimiter)
                    .from_writer(BufWriter::new(file));

                while let Some(ev) = rx.recv().await {
                    match ev {
                        QueryEvent::Columns { columns: cols, .. } => {
                            columns = cols;
                            if options.include_headers {
                                let hdrs: Vec<&str> =
                                    columns.iter().map(|c| c.name.as_str()).collect();
                                wtr.write_record(&hdrs).map_err(map_csv_err)?;
                            }
                        }
                        QueryEvent::Batch { batch, .. } => {
                            for row in batch.rows {
                                let fields: Vec<String> = row
                                    .cells
                                    .iter()
                                    .map(|c| format_csv_cell(c, options.safe_csv_formula_guard))
                                    .collect();
                                wtr.write_record(&fields).map_err(map_csv_err)?;
                                rows_written += 1;
                            }
                        }
                        QueryEvent::Failed { error, .. }
                        | QueryEvent::ConnectionLost { error, .. } => {
                            return Err(error);
                        }
                        QueryEvent::Cancelled { .. } => {
                            return Err(AppError::cancelled("Export cancelled"));
                        }
                        _ => {}
                    }
                }
                wtr.flush()
                    .map_err(|e| AppError::local_storage(format!("Failed flushing CSV: {e}")))?;
            }
            ExportFormat::JsonArray | ExportFormat::Ndjson => {
                let mut wtr = BufWriter::new(file);
                if options.format == ExportFormat::JsonArray {
                    wtr.write_all(b"[\n").map_err(map_io_err)?;
                }
                let mut first = true;
                while let Some(ev) = rx.recv().await {
                    match ev {
                        QueryEvent::Columns { columns: cols, .. } => columns = cols,
                        QueryEvent::Batch { batch, .. } => {
                            for row in batch.rows {
                                let mut obj = serde_json::Map::with_capacity(row.cells.len());
                                for (i, cell) in row.cells.iter().enumerate() {
                                    let key = columns
                                        .get(i)
                                        .map(|c| c.name.clone())
                                        .unwrap_or_else(|| format!("col_{i}"));
                                    obj.insert(key, typed_to_json(cell));
                                }
                                if options.format == ExportFormat::JsonArray {
                                    if !first {
                                        wtr.write_all(b",\n").map_err(map_io_err)?;
                                    }
                                    first = false;
                                }
                                serde_json::to_writer(&mut wtr, &serde_json::Value::Object(obj))
                                    .map_err(|e| AppError::local_storage(e.to_string()))?;
                                if options.format == ExportFormat::Ndjson {
                                    wtr.write_all(b"\n").map_err(map_io_err)?;
                                }
                                rows_written += 1;
                            }
                        }
                        QueryEvent::Failed { error, .. }
                        | QueryEvent::ConnectionLost { error, .. } => {
                            return Err(error);
                        }
                        QueryEvent::Cancelled { .. } => {
                            return Err(AppError::cancelled("Export cancelled"));
                        }
                        _ => {}
                    }
                }
                if options.format == ExportFormat::JsonArray {
                    wtr.write_all(b"\n]\n").map_err(map_io_err)?;
                }
                wtr.flush().map_err(map_io_err)?;
            }
        }

        let _ = worker
            .await
            .map_err(|e| AppError::new(ErrorCategory::DbError, e.to_string()))??;
        Ok(rows_written)
    }

    /// Scans a CSV file to preview headers, sample rows, and validation errors without mutating the DB.
    pub fn preview_csv(
        &self,
        path: &Path,
        delimiter: u8,
        has_headers: bool,
        max_preview_rows: usize,
    ) -> AppResult<CsvImportPreview> {
        let mut rdr = csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .has_headers(has_headers)
            .from_path(path)
            .map_err(map_csv_err)?;

        let headers: Vec<String> = if has_headers {
            rdr.headers()
                .map_err(map_csv_err)?
                .iter()
                .map(ToString::to_string)
                .collect()
        } else {
            Vec::new()
        };

        let mut sample_rows = Vec::new();
        let mut row_errors = Vec::new();
        let mut total = 0usize;

        for (idx, rec) in rdr.records().enumerate() {
            match rec {
                Ok(r) => {
                    total += 1;
                    if !headers.is_empty() && r.len() != headers.len() {
                        row_errors.push(format!(
                            "Row {}: expected {} columns, found {}",
                            idx + 1,
                            headers.len(),
                            r.len()
                        ));
                    }
                    if sample_rows.len() < max_preview_rows {
                        sample_rows.push(r.iter().map(ToString::to_string).collect());
                    }
                }
                Err(e) => {
                    row_errors.push(format!("Row {}: {e}", idx + 1));
                }
            }
        }

        Ok(CsvImportPreview {
            headers,
            sample_rows,
            total_rows_scanned: total,
            row_errors,
        })
    }

    /// Imports a CSV file into a target table inside a single atomic transaction.
    #[allow(clippy::too_many_arguments)]
    pub async fn import_csv_transactional(
        &self,
        profile: &ConnectionProfile,
        session: &Arc<dyn DatabaseSession>,
        path: &Path,
        namespace: &str,
        table: &str,
        column_mapping: &[String],
        delimiter: u8,
        treat_empty_as_null: bool,
    ) -> AppResult<usize> {
        if profile.readonly {
            return Err(AppError::permission_denied(
                "CSV import is blocked on read-only connections.",
            ));
        }
        if column_mapping.is_empty() {
            return Err(AppError::new(
                ErrorCategory::Unsupported,
                "CSV import requires at least one mapped column",
            ));
        }

        let table_ref = qualify_table(profile.engine, namespace, table)?;
        let mut quoted_cols = Vec::with_capacity(column_mapping.len());
        let mut placeholders = Vec::with_capacity(column_mapping.len());
        for (idx, col) in column_mapping.iter().enumerate() {
            quoted_cols.push(quote_ident(profile.engine, col)?);
            placeholders.push(placeholder(profile.engine, idx + 1));
        }
        let insert_sql = format!(
            "INSERT INTO {table_ref} ({}) VALUES ({})",
            quoted_cols.join(", "),
            placeholders.join(", ")
        );

        let mut rdr = csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .has_headers(true)
            .from_path(path)
            .map_err(map_csv_err)?;

        let mut records: Vec<Vec<TypedValue>> = Vec::new();
        for (idx, rec) in rdr.records().enumerate() {
            let r = rec.map_err(|e| {
                AppError::local_storage(format!("CSV parse error at row {}: {e}", idx + 1))
            })?;
            if r.len() < column_mapping.len() {
                return Err(AppError::local_storage(format!(
                    "CSV row {} has {} fields, expected at least {}",
                    idx + 1,
                    r.len(),
                    column_mapping.len()
                )));
            }
            let vals: Vec<TypedValue> = (0..column_mapping.len())
                .map(|i| {
                    let s = &r[i];
                    if (treat_empty_as_null && s.is_empty()) || s == "\\N" {
                        TypedValue::Null
                    } else {
                        TypedValue::Text(s.to_string())
                    }
                })
                .collect();
            records.push(vals);
        }

        session.begin_transaction(false).await?;
        let mut inserted = 0usize;
        for row_vals in &records {
            if let Err(e) = session.execute_dml(&insert_sql, row_vals).await {
                let _ = session.rollback_transaction().await;
                return Err(e);
            }
            inserted += 1;
        }
        session.commit_transaction().await?;
        Ok(inserted)
    }

    pub fn read_sql_script(&self, path: &Path, max_bytes: usize) -> AppResult<String> {
        let meta = std::fs::metadata(path).map_err(map_io_err)?;
        if meta.len() as usize > max_bytes {
            return Err(AppError::local_storage(format!(
                "SQL script exceeds safe editor limit ({} MiB)",
                max_bytes / (1024 * 1024)
            )));
        }
        std::fs::read_to_string(path).map_err(map_io_err)
    }

    pub fn save_sql_script_atomic(&self, path: &Path, sql: &str) -> AppResult<()> {
        let tmp = temp_sibling_path(path);
        std::fs::write(&tmp, sql).map_err(map_io_err)?;
        std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            map_io_err(e)
        })
    }
}

fn temp_sibling_path(dest: &Path) -> PathBuf {
    let fname = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("export");
    dest.with_file_name(format!(".{fname}.{}.tmp", Uuid::new_v4()))
}

fn format_csv_cell(cell: &TypedValue, formula_guard: bool) -> String {
    let raw = match cell {
        TypedValue::Null | TypedValue::Default => return String::new(),
        TypedValue::Bytes(b) => base64::engine::general_purpose::STANDARD.encode(b),
        other => other.display_full(),
    };
    if formula_guard
        && raw
            .chars()
            .next()
            .is_some_and(|c| matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r'))
    {
        format!("'{raw}")
    } else {
        raw
    }
}

fn typed_to_json(cell: &TypedValue) -> serde_json::Value {
    match cell {
        TypedValue::Null | TypedValue::Default => serde_json::Value::Null,
        TypedValue::Bool(b) => serde_json::Value::Bool(*b),
        TypedValue::Int(i) => serde_json::json!(i),
        TypedValue::UInt(u) => serde_json::json!(u),
        // Preserve arbitrary precision Decimal as exact string in JSON
        TypedValue::Decimal(d) => serde_json::Value::String(d.to_string()),
        TypedValue::Float(f) => serde_json::Number::from_f64(*f)
            .map(serde_json::Value::Number)
            .unwrap_or_else(|| serde_json::Value::String(f.to_string())),
        TypedValue::Text(s)
        | TypedValue::Date(s)
        | TypedValue::Time(s)
        | TypedValue::Timestamp(s) => serde_json::Value::String(s.clone()),
        TypedValue::Bytes(b) => {
            serde_json::Value::String(base64::engine::general_purpose::STANDARD.encode(b))
        }
        TypedValue::Uuid(u) => serde_json::Value::String(u.to_string()),
        TypedValue::Json(v) => v.clone(),
        TypedValue::Array(items) => {
            serde_json::Value::Array(items.iter().map(typed_to_json).collect())
        }
        TypedValue::Opaque { display, .. } => serde_json::Value::String(display.clone()),
    }
}

fn map_csv_err(e: csv::Error) -> AppError {
    AppError::local_storage(format!("CSV error: {e}"))
}

fn map_io_err(e: std::io::Error) -> AppError {
    AppError::local_storage(format!("File I/O error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ds_db_drivers::SqliteDriver;
    use ds_domain::{DatabaseDriver, ResolvedEndpoint};
    use tempfile::TempDir;

    #[tokio::test]
    async fn streaming_csv_export_guards_formulas_and_imports_transactionally() {
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("io.sqlite3");
        let profile = ConnectionProfile::new_sqlite("IO Test", db_path);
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
                "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT)",
                &[],
            )
            .await
            .unwrap();
        session
            .execute_dml(
                "INSERT INTO notes (id, body) VALUES (1, '=CMD|\"/C calc\"!A0'), (2, 'safe')",
                &[],
            )
            .await
            .unwrap();

        let io = ImportExportService::new();
        let out_csv = dir.path().join("notes.csv");
        let count = io
            .export_query_streaming(
                &session,
                "SELECT id, body FROM notes ORDER BY id",
                &[],
                &out_csv,
                ExportOptions::default(),
            )
            .await
            .unwrap();
        assert_eq!(count, 2);
        let content = std::fs::read_to_string(&out_csv).unwrap();
        assert!(content.contains("'=CMD"));

        // Export NDJSON
        let out_ndjson = dir.path().join("notes.ndjson");
        let jcount = io
            .export_query_streaming(
                &session,
                "SELECT id, body FROM notes ORDER BY id",
                &[],
                &out_ndjson,
                ExportOptions {
                    format: ExportFormat::Ndjson,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(jcount, 2);

        // Import CSV into a second table
        session
            .execute_dml("CREATE TABLE notes_copy (id TEXT, body TEXT)", &[])
            .await
            .unwrap();
        let preview = io.preview_csv(&out_csv, b',', true, 10).unwrap();
        assert_eq!(preview.headers, vec!["id", "body"]);
        assert_eq!(preview.total_rows_scanned, 2);

        let imported = io
            .import_csv_transactional(
                &profile,
                &session,
                &out_csv,
                "main",
                "notes_copy",
                &["id".to_string(), "body".to_string()],
                b',',
                true,
            )
            .await
            .unwrap();
        assert_eq!(imported, 2);
    }
}
