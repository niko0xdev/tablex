//! Dialect-aware SQL quoting, statement splitting, browse query generation,
//! safe optimistic-concurrency DML generation, and advisory destructive-SQL detection.

use ds_domain::{
    AppError, AppResult, ColumnFilter, EditOp, EngineKind, ErrorCategory, FilterOperator,
    GeneratedStatement, PendingEdit, SortDirection, TableBrowseQuery, TableMeta, TypedValue,
};
use sha2::{Digest, Sha256};

/// Safely quotes a single SQL identifier per engine dialect.
pub fn quote_ident(engine: EngineKind, ident: &str) -> AppResult<String> {
    if ident.is_empty() || ident.contains('\0') {
        return Err(AppError::new(
            ErrorCategory::Unsupported,
            "Invalid SQL identifier (empty or contains NUL byte)",
        ));
    }
    match engine {
        EngineKind::Postgres | EngineKind::Sqlite => {
            Ok(format!("\"{}\"", ident.replace('"', "\"\"")))
        }
        EngineKind::Mysql | EngineKind::MariaDb => Ok(format!("`{}`", ident.replace('`', "``"))),
    }
}

/// Safely qualifies a schema/namespace and table name.
pub fn qualify_table(engine: EngineKind, namespace: &str, table: &str) -> AppResult<String> {
    let qt = quote_ident(engine, table)?;
    if namespace.is_empty() || (engine == EngineKind::Sqlite && namespace == "main") {
        Ok(qt)
    } else {
        let qns = quote_ident(engine, namespace)?;
        Ok(format!("{qns}.{qt}"))
    }
}

/// Returns the parameter placeholder for 1-based position `idx`.
pub fn placeholder(engine: EngineKind, idx: usize) -> String {
    match engine {
        EngineKind::Postgres => format!("${idx}"),
        EngineKind::Sqlite | EngineKind::Mysql | EngineKind::MariaDb => "?".to_string(),
    }
}

/// Computes a stable SHA-256 hex digest of a SQL statement for history indexing.
pub fn statement_hash(sql: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(sql.trim().as_bytes());
    hex::encode(hasher.finalize())
}

/// Span of a single SQL statement within an editor buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlStatementSpan {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

/// Dialect-aware SQL statement splitter handling comments, quotes, escapes, and PG dollar quotes.
pub fn split_statements(engine: EngineKind, sql: &str) -> Vec<SqlStatementSpan> {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut stmt_start = 0;
    let mut out = Vec::new();

    let mut in_single = false;
    let mut in_double = false;
    let mut in_backtick = false;
    let mut in_line_comment = false;
    let mut block_comment_depth: usize = 0;
    let mut dollar_tag: Option<String> = None;

    while i < len {
        let b = bytes[i];

        if in_line_comment {
            if b == b'\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }

        if block_comment_depth > 0 {
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' && engine == EngineKind::Postgres {
                block_comment_depth += 1;
                i += 2;
                continue;
            }
            if b == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                block_comment_depth -= 1;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }

        if let Some(ref tag) = dollar_tag {
            if bytes[i..].starts_with(tag.as_bytes()) {
                i += tag.len();
                dollar_tag = None;
                continue;
            }
            i += 1;
            continue;
        }

        if in_single {
            if b == b'\\'
                && matches!(engine, EngineKind::Mysql | EngineKind::MariaDb)
                && i + 1 < len
            {
                i += 2;
                continue;
            }
            if b == b'\'' {
                if i + 1 < len && bytes[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                in_single = false;
            }
            i += 1;
            continue;
        }

        if in_double {
            if b == b'"' {
                if i + 1 < len && bytes[i + 1] == b'"' {
                    i += 2;
                    continue;
                }
                in_double = false;
            }
            i += 1;
            continue;
        }

        if in_backtick {
            if b == b'`' {
                if i + 1 < len && bytes[i + 1] == b'`' {
                    i += 2;
                    continue;
                }
                in_backtick = false;
            }
            i += 1;
            continue;
        }

        // Start of line comment: -- or # (MySQL/MariaDB)
        if b == b'-' && i + 1 < len && bytes[i + 1] == b'-' {
            in_line_comment = true;
            i += 2;
            continue;
        }
        if b == b'#' && matches!(engine, EngineKind::Mysql | EngineKind::MariaDb) {
            in_line_comment = true;
            i += 1;
            continue;
        }

        // Start of block comment
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            block_comment_depth = 1;
            i += 2;
            continue;
        }

        // Start of PostgreSQL dollar quote: $$ or $tag$
        if b == b'$'
            && engine == EngineKind::Postgres
            && let Some(tag) = parse_dollar_tag(&sql[i..])
        {
            i += tag.len();
            dollar_tag = Some(tag);
            continue;
        }

        if b == b'\'' {
            in_single = true;
            i += 1;
            continue;
        }
        if b == b'"' {
            in_double = true;
            i += 1;
            continue;
        }
        if b == b'`' && matches!(engine, EngineKind::Mysql | EngineKind::MariaDb) {
            in_backtick = true;
            i += 1;
            continue;
        }

        if b == b';' {
            let slice = sql[stmt_start..i].trim();
            if !slice.is_empty() {
                out.push(SqlStatementSpan {
                    start: stmt_start,
                    end: i + 1,
                    text: slice.to_string(),
                });
            }
            stmt_start = i + 1;
        }
        i += 1;
    }

    if stmt_start < len {
        let slice = sql[stmt_start..len].trim();
        if !slice.is_empty() {
            out.push(SqlStatementSpan {
                start: stmt_start,
                end: len,
                text: slice.to_string(),
            });
        }
    }

    out
}

fn parse_dollar_tag(rest: &str) -> Option<String> {
    let bytes = rest.as_bytes();
    if bytes.is_empty() || bytes[0] != b'$' {
        return None;
    }
    let mut j = 1;
    while j < bytes.len() {
        let c = bytes[j];
        if c == b'$' {
            return Some(rest[..=j].to_string());
        }
        if !(c.is_ascii_alphanumeric() || c == b'_') || (j == 1 && c.is_ascii_digit()) {
            return None;
        }
        j += 1;
    }
    None
}

/// Finds the single SQL statement under `cursor_byte_offset` for `Cmd+Return` execution.
pub fn statement_at_cursor(
    engine: EngineKind,
    sql: &str,
    cursor_byte_offset: usize,
) -> Option<SqlStatementSpan> {
    let spans = split_statements(engine, sql);
    if spans.is_empty() {
        return None;
    }
    if let Some(found) = spans
        .iter()
        .find(|s| cursor_byte_offset >= s.start && cursor_byte_offset <= s.end)
    {
        return Some(found.clone());
    }
    spans.last().cloned()
}

/// Supplemental advisory classifier for destructive or unfiltered write SQL.
/// Never used as the sole security boundary (server read-only mode & roles enforce prod safety).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DestructiveSqlWarning {
    pub reason: String,
    pub severity: &'static str,
}

pub fn analyze_destructive_sql(sql: &str) -> Option<DestructiveSqlWarning> {
    let upper = strip_leading_comments(sql).to_ascii_uppercase();
    if starts_with_keyword(&upper, "DROP") {
        return Some(DestructiveSqlWarning {
            reason: "Statement drops database objects (DROP).".to_string(),
            severity: "high",
        });
    }
    if starts_with_keyword(&upper, "TRUNCATE") {
        return Some(DestructiveSqlWarning {
            reason: "Statement truncates an entire table (TRUNCATE).".to_string(),
            severity: "high",
        });
    }
    if starts_with_keyword(&upper, "DELETE") && !contains_keyword(&upper, "WHERE") {
        return Some(DestructiveSqlWarning {
            reason: "DELETE statement has no WHERE clause and will delete every row.".to_string(),
            severity: "high",
        });
    }
    if starts_with_keyword(&upper, "UPDATE") && !contains_keyword(&upper, "WHERE") {
        return Some(DestructiveSqlWarning {
            reason: "UPDATE statement has no WHERE clause and will modify every row.".to_string(),
            severity: "high",
        });
    }
    if starts_with_keyword(&upper, "ALTER") {
        return Some(DestructiveSqlWarning {
            reason: "Statement alters schema structure (ALTER).".to_string(),
            severity: "medium",
        });
    }
    None
}

fn starts_with_keyword(upper: &str, kw: &str) -> bool {
    upper
        .strip_prefix(kw)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

fn contains_keyword(upper: &str, kw: &str) -> bool {
    let bytes = upper.as_bytes();
    let kw_len = kw.len();
    for (idx, _) in upper.match_indices(kw) {
        let before_ok =
            idx == 0 || (!bytes[idx - 1].is_ascii_alphanumeric() && bytes[idx - 1] != b'_');
        let after_idx = idx + kw_len;
        let after_ok = after_idx == bytes.len()
            || (!bytes[after_idx].is_ascii_alphanumeric() && bytes[after_idx] != b'_');
        if before_ok && after_ok {
            return true;
        }
    }
    false
}

fn strip_leading_comments(sql: &str) -> String {
    let mut s = sql.trim_start();
    loop {
        if let Some(rest) = s.strip_prefix("--").or_else(|| s.strip_prefix('#')) {
            s = rest
                .split_once('\n')
                .map_or("", |(_, after)| after)
                .trim_start();
        } else if let Some(rest) = s.strip_prefix("/*") {
            s = rest
                .split_once("*/")
                .map_or("", |(_, after)| after)
                .trim_start();
        } else {
            break;
        }
    }
    s.to_string()
}

/// Builds a parameterized server-side browse query (filter, sort, keyset or offset paging).
pub fn build_browse_query(
    engine: EngineKind,
    query: &TableBrowseQuery,
) -> AppResult<(String, Vec<TypedValue>, Option<String>)> {
    let table_ref = qualify_table(engine, &query.namespace, &query.table)?;
    let mut sql = format!("SELECT * FROM {table_ref}");
    let mut params: Vec<TypedValue> = Vec::new();
    let mut predicates: Vec<String> = Vec::new();

    for filter in &query.filters {
        predicates.push(build_filter_predicate(engine, filter, &mut params)?);
    }

    if let Some(raw) = query
        .raw_where
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        predicates.push(format!("({raw})"));
    }

    // Keyset pagination predicate when active sort + cursor is provided
    let mut using_keyset = false;
    if let (Some((sort_col, dir)), Some(cursor)) = (&query.sort_by, &query.keyset_after)
        && let Some((_, val)) = cursor.iter().find(|(c, _)| c == sort_col)
    {
        let qcol = quote_ident(engine, sort_col)?;
        params.push(val.clone());
        let ph = placeholder(engine, params.len());
        let op = match dir {
            SortDirection::Asc => ">",
            SortDirection::Desc => "<",
        };
        predicates.push(format!("{qcol} {op} {ph}"));
        using_keyset = true;
    }

    if !predicates.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&predicates.join(" AND "));
    }

    // Stable sorting with optional tie-breakers
    let mut order_parts: Vec<String> = Vec::new();
    if let Some((col, dir)) = &query.sort_by {
        let dir_kw = match dir {
            SortDirection::Asc => "ASC",
            SortDirection::Desc => "DESC",
        };
        order_parts.push(format!("{} {dir_kw}", quote_ident(engine, col)?));
    }
    for tb in &query.tie_breaker_columns {
        if query.sort_by.as_ref().is_none_or(|(c, _)| c != tb) {
            order_parts.push(format!("{} ASC", quote_ident(engine, tb)?));
        }
    }
    if !order_parts.is_empty() {
        sql.push_str(" ORDER BY ");
        sql.push_str(&order_parts.join(", "));
    }

    let limit = query.page_size.clamp(1, 5000);
    // Fetch limit + 1 to detect has_more without needing expensive COUNT(*)
    sql.push_str(&format!(" LIMIT {}", limit + 1));

    let mut perf_warning = None;
    if !using_keyset && query.page_offset > 0 {
        sql.push_str(&format!(" OFFSET {}", query.page_offset));
        if query.page_offset >= 10_000 {
            perf_warning = Some(format!(
                "Large OFFSET ({}) may scan many rows on remote databases; sort by a unique key to enable keyset pagination.",
                query.page_offset
            ));
        }
    }

    Ok((sql, params, perf_warning))
}

fn build_filter_predicate(
    engine: EngineKind,
    filter: &ColumnFilter,
    params: &mut Vec<TypedValue>,
) -> AppResult<String> {
    let qcol = quote_ident(engine, &filter.column)?;
    match filter.operator {
        FilterOperator::IsNull => Ok(format!("{qcol} IS NULL")),
        FilterOperator::IsNotNull => Ok(format!("{qcol} IS NOT NULL")),
        FilterOperator::Eq
        | FilterOperator::NotEq
        | FilterOperator::Gt
        | FilterOperator::Gte
        | FilterOperator::Lt
        | FilterOperator::Lte => {
            let val = filter.value.clone().unwrap_or(TypedValue::Null);
            params.push(val);
            let ph = placeholder(engine, params.len());
            let op = match filter.operator {
                FilterOperator::Eq => "=",
                FilterOperator::NotEq => "<>",
                FilterOperator::Gt => ">",
                FilterOperator::Gte => ">=",
                FilterOperator::Lt => "<",
                FilterOperator::Lte => "<=",
                _ => unreachable!(),
            };
            Ok(format!("{qcol} {op} {ph}"))
        }
        FilterOperator::Contains | FilterOperator::StartsWith => {
            let raw = filter
                .value
                .as_ref()
                .map(TypedValue::display_full)
                .unwrap_or_default();
            let escaped = raw
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            let pattern = match filter.operator {
                FilterOperator::Contains => format!("%{escaped}%"),
                FilterOperator::StartsWith => format!("{escaped}%"),
                _ => unreachable!(),
            };
            params.push(TypedValue::Text(pattern));
            let ph = placeholder(engine, params.len());
            match engine {
                EngineKind::Postgres => Ok(format!("CAST({qcol} AS TEXT) ILIKE {ph} ESCAPE '\\'")),
                EngineKind::Sqlite | EngineKind::Mysql | EngineKind::MariaDb => {
                    Ok(format!("{qcol} LIKE {ph} ESCAPE '\\'"))
                }
            }
        }
    }
}

/// Generates safe parameterized SQL with dialect NULL-safe optimistic concurrency predicates.
pub fn build_pending_edit_sql(
    engine: EngineKind,
    edit: &PendingEdit,
) -> AppResult<GeneratedStatement> {
    let table_ref = qualify_table(engine, &edit.namespace, &edit.table)?;
    let mut params: Vec<TypedValue> = Vec::new();

    match &edit.op {
        EditOp::Insert { values } => {
            let mut cols = Vec::new();
            let mut vals = Vec::new();
            for (col, val) in values {
                if val.is_default() {
                    continue; // Preserve server DEFAULT cleanly
                }
                cols.push(quote_ident(engine, col)?);
                params.push(val.clone());
                vals.push(placeholder(engine, params.len()));
            }
            let sql = if cols.is_empty() {
                match engine {
                    EngineKind::Mysql | EngineKind::MariaDb => {
                        format!("INSERT INTO {table_ref} () VALUES ()")
                    }
                    EngineKind::Postgres | EngineKind::Sqlite => {
                        format!("INSERT INTO {table_ref} DEFAULT VALUES")
                    }
                }
            } else {
                format!(
                    "INSERT INTO {table_ref} ({}) VALUES ({})",
                    cols.join(", "),
                    vals.join(", ")
                )
            };
            Ok(GeneratedStatement {
                sql,
                params,
                expected_affected_rows: 1,
            })
        }
        EditOp::Update {
            key,
            original_values,
            new_values,
        } => {
            if key.columns.is_empty() {
                return Err(AppError::new(
                    ErrorCategory::Conflict,
                    "Cannot UPDATE row without a stable primary or unique key",
                ));
            }
            if new_values.is_empty() {
                return Err(AppError::new(
                    ErrorCategory::Unsupported,
                    "UPDATE pending edit contains no modified columns",
                ));
            }
            let mut sets = Vec::new();
            for (col, val) in new_values {
                let qcol = quote_ident(engine, col)?;
                if val.is_default() {
                    sets.push(format!("{qcol} = DEFAULT"));
                } else {
                    params.push(val.clone());
                    let ph = placeholder(engine, params.len());
                    sets.push(format!("{qcol} = {ph}"));
                }
            }

            let mut where_parts = Vec::new();
            for (kcol, kval) in &key.columns {
                where_parts.push(null_safe_eq(engine, kcol, kval, &mut params)?);
            }
            for (ocol, oval) in original_values {
                if !key.columns.iter().any(|(k, _)| k == ocol) {
                    where_parts.push(null_safe_eq(engine, ocol, oval, &mut params)?);
                }
            }

            let sql = format!(
                "UPDATE {table_ref} SET {} WHERE {}",
                sets.join(", "),
                where_parts.join(" AND ")
            );
            Ok(GeneratedStatement {
                sql,
                params,
                expected_affected_rows: 1,
            })
        }
        EditOp::Delete {
            key,
            original_values,
        } => {
            if key.columns.is_empty() {
                return Err(AppError::new(
                    ErrorCategory::Conflict,
                    "Cannot DELETE row without a stable primary or unique key",
                ));
            }
            let mut where_parts = Vec::new();
            for (kcol, kval) in &key.columns {
                where_parts.push(null_safe_eq(engine, kcol, kval, &mut params)?);
            }
            for (ocol, oval) in original_values {
                if !key.columns.iter().any(|(k, _)| k == ocol) {
                    where_parts.push(null_safe_eq(engine, ocol, oval, &mut params)?);
                }
            }
            let sql = format!(
                "DELETE FROM {table_ref} WHERE {}",
                where_parts.join(" AND ")
            );
            Ok(GeneratedStatement {
                sql,
                params,
                expected_affected_rows: 1,
            })
        }
    }
}

/// Dialect NULL-safe equality comparison for optimistic concurrency verification.
fn null_safe_eq(
    engine: EngineKind,
    col: &str,
    val: &TypedValue,
    params: &mut Vec<TypedValue>,
) -> AppResult<String> {
    let qcol = quote_ident(engine, col)?;
    if val.is_null() {
        return Ok(format!("{qcol} IS NULL"));
    }
    params.push(val.clone());
    let ph = placeholder(engine, params.len());
    match engine {
        EngineKind::Postgres => Ok(format!("{qcol} IS NOT DISTINCT FROM {ph}")),
        EngineKind::Sqlite => Ok(format!("{qcol} IS {ph}")),
        EngineKind::Mysql | EngineKind::MariaDb => Ok(format!("{qcol} <=> {ph}")),
    }
}

/// Synthesizes a readable DDL preview when an engine does not return raw `SHOW CREATE TABLE`.
pub fn synthesize_table_ddl(engine: EngineKind, meta: &TableMeta) -> String {
    if let Some(ref ddl) = meta.ddl {
        return ddl.clone();
    }
    let qtable =
        qualify_table(engine, &meta.namespace, &meta.name).unwrap_or_else(|_| meta.name.clone());
    let mut lines = Vec::new();
    for col in &meta.columns {
        let qcol = quote_ident(engine, &col.name).unwrap_or_else(|_| col.name.clone());
        let mut line = format!("  {qcol} {}", col.data_type);
        if !col.nullable {
            line.push_str(" NOT NULL");
        }
        if let Some(ref def) = col.default_expr {
            line.push_str(&format!(" DEFAULT {def}"));
        }
        lines.push(line);
    }
    if !meta.primary_key_columns.is_empty() {
        let pks: Vec<String> = meta
            .primary_key_columns
            .iter()
            .map(|c| quote_ident(engine, c).unwrap_or_else(|_| c.clone()))
            .collect();
        lines.push(format!("  PRIMARY KEY ({})", pks.join(", ")));
    }
    format!("CREATE TABLE {qtable} (\n{}\n);", lines.join(",\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ds_domain::RowKey;
    use uuid::Uuid;

    #[test]
    fn splits_postgres_dollar_quotes_and_comments_without_naive_semicolon() {
        let sql = r#"
            -- first statement; with semicolon in comment
            CREATE FUNCTION foo() RETURNS text AS $$
                SELECT 'a;b';
            $$ LANGUAGE sql;
            SELECT /* block; comment */ 'hello;world' AS msg;
        "#;
        let parts = split_statements(EngineKind::Postgres, sql);
        assert_eq!(parts.len(), 2);
        assert!(parts[0].text.contains("SELECT 'a;b';"));
        assert!(parts[1].text.contains("'hello;world'"));
    }

    #[test]
    fn quotes_unicode_and_injected_identifiers_safely() {
        assert_eq!(
            quote_ident(EngineKind::Postgres, r#"user"name; DROP TABLE x"#).unwrap(),
            r#""user""name; DROP TABLE x""#
        );
        assert_eq!(
            quote_ident(EngineKind::Mysql, "tên`bảng").unwrap(),
            "`tên``bảng`"
        );
    }

    #[test]
    fn generates_optimistic_concurrency_update_with_null_safe_predicates() {
        let edit = PendingEdit {
            id: Uuid::new_v4(),
            namespace: "public".to_string(),
            table: "users".to_string(),
            op: EditOp::Update {
                key: RowKey {
                    columns: vec![("id".to_string(), TypedValue::Int(42))],
                },
                original_values: vec![("bio".to_string(), TypedValue::Null)],
                new_values: vec![("bio".to_string(), TypedValue::Text("hello".to_string()))],
            },
            conflict: None,
        };

        let pg = build_pending_edit_sql(EngineKind::Postgres, &edit).unwrap();
        assert_eq!(
            pg.sql,
            r#"UPDATE "public"."users" SET "bio" = $1 WHERE "id" IS NOT DISTINCT FROM $2 AND "bio" IS NULL"#
        );
        assert_eq!(pg.params.len(), 2);

        let my = build_pending_edit_sql(EngineKind::Mysql, &edit).unwrap();
        assert_eq!(
            my.sql,
            "UPDATE `public`.`users` SET `bio` = ? WHERE `id` <=> ? AND `bio` IS NULL"
        );
    }

    #[test]
    fn detects_unfiltered_delete_and_drop() {
        assert!(analyze_destructive_sql("DELETE FROM users;").is_some());
        assert!(analyze_destructive_sql("DELETE FROM users WHERE id = 1;").is_none());
        assert!(analyze_destructive_sql("-- comment\nDROP TABLE users;").is_some());
    }

    #[test]
    fn splits_utf8_dollar_quotes_mysql_hash_comments_and_nested_pg_comments() {
        // Non-ASCII Vietnamese text inside PostgreSQL $$...$$ must never slice at non-char boundary.
        let pg_sql = "SELECT $tag$Xin chào Tiếng Việt; $$ không cắt$tag$; SELECT /* outer /* inner ; */ still */ 1;";
        let pg_parts = split_statements(EngineKind::Postgres, pg_sql);
        assert_eq!(pg_parts.len(), 2);
        assert!(
            pg_parts[0]
                .text
                .contains("Xin chào Tiếng Việt; $$ không cắt")
        );

        // MySQL `#` comment followed immediately by newline must not swallow next statement,
        // nor split on `;` inside `#`.
        let my_sql = "#;\nSELECT 1;\n# comment; ignored\nSELECT 2;";
        let my_parts = split_statements(EngineKind::Mysql, my_sql);
        assert_eq!(my_parts.len(), 2);
        assert!(my_parts[0].text.ends_with("SELECT 1"));
        assert!(my_parts[1].text.ends_with("SELECT 2"));
    }

    #[test]
    fn analyzes_multiline_and_hash_comment_destructive_sql() {
        assert!(analyze_destructive_sql("DELETE\nFROM users;").is_some());
        assert!(analyze_destructive_sql("UPDATE\nusers SET active = false;").is_some());
        assert!(analyze_destructive_sql("DROP\nTABLE users;").is_some());
        assert!(analyze_destructive_sql("# comment\nTRUNCATE\nTABLE users;").is_some());
        assert!(analyze_destructive_sql("DELETE FROM users\nWHERE\nid = 1;").is_none());
        assert!(analyze_destructive_sql("UPDATE users SET active = 1\nWHERE id = 1;").is_none());
    }

    #[test]
    fn statement_at_cursor_and_browse_keyset_and_edits() {
        let sql = "SELECT 1; SELECT 2;";
        assert_eq!(
            statement_at_cursor(EngineKind::Postgres, sql, 2)
                .unwrap()
                .text,
            "SELECT 1"
        );
        assert_eq!(
            statement_at_cursor(EngineKind::Postgres, sql, 12)
                .unwrap()
                .text,
            "SELECT 2"
        );

        let query = TableBrowseQuery {
            namespace: "main".to_string(),
            table: "events".to_string(),
            filters: vec![ColumnFilter {
                column: "name".to_string(),
                operator: FilterOperator::Contains,
                value: Some(TypedValue::Text("100%_ok".to_string())),
            }],
            raw_where: None,
            sort_by: Some(("id".to_string(), SortDirection::Asc)),
            tie_breaker_columns: vec!["id".to_string()],
            keyset_after: Some(vec![("id".to_string(), TypedValue::Int(10))]),
            page_offset: 0,
            page_size: 25,
        };
        let (browse_sql, browse_params, warn) =
            build_browse_query(EngineKind::Sqlite, &query).unwrap();
        assert!(browse_sql.contains(r#"LIKE ? ESCAPE '\'"#));
        assert!(browse_sql.contains(r#""id" > ?"#));
        assert!(browse_sql.contains("LIMIT 26"));
        assert!(warn.is_none());
        assert_eq!(
            browse_params[0],
            TypedValue::Text("%100\\%\\_ok%".to_string())
        );

        let del = PendingEdit {
            id: Uuid::new_v4(),
            namespace: "main".to_string(),
            table: "events".to_string(),
            op: EditOp::Delete {
                key: RowKey {
                    columns: vec![("id".to_string(), TypedValue::Int(7))],
                },
                original_values: vec![],
            },
            conflict: None,
        };
        let del_stmt = build_pending_edit_sql(EngineKind::Sqlite, &del).unwrap();
        assert_eq!(del_stmt.sql, r#"DELETE FROM "events" WHERE "id" IS ?"#);
    }
}
