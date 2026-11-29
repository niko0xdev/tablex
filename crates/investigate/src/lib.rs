//! Record lookup and relation trace for investigating bugs from the database.
//!
//! A developer pastes an ID, email, or reference from a ticket; [`lookup`] finds the key
//! columns it could live in and plans one bounded read per column. From a found row,
//! [`trace`] walks foreign keys to parent and child rows, [`timeline`] orders the rows'
//! timestamps, and [`evidence`] renders the whole trace as Markdown for a ticket.
//!
//! This crate is pure logic. It plans parameterised, single-statement `SELECT`s with a row
//! limit and never executes them; the engine runs them read-only with a timeout. On
//! Production, every read must be able to use an index: lookups only consider indexed
//! columns, and child rows are only followed through indexed foreign key columns.

pub mod evidence;
pub mod lookup;
pub mod relations;
mod sql;
pub mod timeline;
pub mod trace;

use ds_domain::{Environment, TableMeta, TypedValue};

pub use evidence::{EvidenceContext, evidence_markdown, is_secret_column};
pub use lookup::{
    CandidateReason, CandidateSearch, LookupCandidate, LookupCoverage, ProbeValue,
    lookup_candidates, lookup_query, parse_probe,
};
pub use relations::{Relation, RelationOrigin, relations};
pub use timeline::{TimelineEvent, timeline};
pub use trace::{
    Direction, EdgeOutcome, EdgePlan, EdgeState, EdgeStatus, PlanContext, QueryLogEntry, Trace,
    TraceNode, TraceRow, plan_edges,
};

/// A table by namespace and name, as the engine's metadata reports them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TableKey {
    pub namespace: String,
    pub name: String,
}

impl TableKey {
    pub fn new(namespace: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            name: name.into(),
        }
    }

    pub fn of(meta: &TableMeta) -> Self {
        Self::new(&meta.namespace, &meta.name)
    }

    /// `namespace.name`, or just `name` for SQLite's `main` and empty namespaces.
    pub fn display(&self) -> String {
        if self.namespace.is_empty() || self.namespace == "main" {
            self.name.clone()
        } else {
            format!("{}.{}", self.namespace, self.name)
        }
    }
}

/// The table described by `key`, when its metadata has been loaded.
pub fn find_table<'a>(tables: &'a [TableMeta], key: &TableKey) -> Option<&'a TableMeta> {
    tables
        .iter()
        .find(|t| t.namespace == key.namespace && t.name == key.name)
}

/// How much one investigation may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Rows shown per lookup candidate.
    pub lookup_rows: usize,
    /// Columns searched per lookup (one read each).
    pub lookup_columns: usize,
    /// Rows shown per followed relation.
    pub edge_rows: usize,
    /// Relations are not followed from rows this many steps from the starting row.
    pub max_depth: usize,
    /// Timeout for each read, in seconds.
    pub timeout_secs: u64,
}

impl Limits {
    /// Production reads stop after at most 10 seconds and other environments after at most
    /// 30, never longer than the connection's own query timeout.
    pub fn for_environment(environment: Environment, query_timeout_secs: u64) -> Self {
        let ceiling = if environment.is_production() { 10 } else { 30 };
        Self {
            lookup_rows: 20,
            lookup_columns: 40,
            edge_rows: 10,
            max_depth: 4,
            timeout_secs: query_timeout_secs.clamp(5, ceiling),
        }
    }
}

/// One planned read: a single parameterised `SELECT` with a row limit.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceQuery {
    pub sql: String,
    pub params: Vec<TypedValue>,
    /// The column each parameter is compared with, so displays can redact secrets.
    pub param_columns: Vec<String>,
    /// Rows the caller shows. The SQL asks for one more, so a full page means more exist.
    pub row_limit: usize,
}

impl TraceQuery {
    /// The SQL followed by one comment line per parameter, for evidence and Activity. A
    /// value bound for a secret-like column is redacted, as it is in the row tables.
    pub fn display_sql(&self) -> String {
        let mut out = self.sql.clone();
        for (i, p) in self.params.iter().enumerate() {
            let secret = self
                .param_columns
                .get(i)
                .is_some_and(|c| is_secret_column(c));
            let shown = if secret && !p.is_null() {
                evidence::REDACTED.to_string()
            } else {
                sql::literal_preview(p)
            };
            out.push_str(&format!("\n-- ${} = {shown}", i + 1));
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use ds_domain::{ColumnSchema, ForeignKeyMeta, IndexMeta, SchemaObjectKind, TableMeta};

    pub fn col(name: &str, data_type: &str) -> ColumnSchema {
        ColumnSchema {
            name: name.to_string(),
            data_type: data_type.to_string(),
            nullable: true,
            default_expr: None,
            is_primary_key: false,
            is_unique: false,
            comment: None,
            ordinal: 0,
        }
    }

    pub fn table(name: &str, cols: Vec<ColumnSchema>, pk: &[&str]) -> TableMeta {
        let mut columns = cols;
        for (i, c) in columns.iter_mut().enumerate() {
            c.ordinal = i;
            if pk.contains(&c.name.as_str()) {
                c.is_primary_key = true;
                c.nullable = false;
            }
        }
        TableMeta {
            namespace: "public".to_string(),
            name: name.to_string(),
            kind: SchemaObjectKind::Table,
            columns,
            primary_key_columns: pk.iter().map(|s| s.to_string()).collect(),
            indexes: Vec::new(),
            foreign_keys: Vec::new(),
            ddl: None,
            ddl_warning: None,
            supports_rowid_fallback: false,
        }
    }

    pub fn index(t: &mut TableMeta, cols: &[&str], unique: bool) {
        t.indexes.push(IndexMeta {
            name: format!("{}_{}_idx", t.name, cols.join("_")),
            columns: cols.iter().map(|s| s.to_string()).collect(),
            is_unique: unique,
            is_primary: false,
            definition: None,
        });
    }

    pub fn fk(t: &mut TableMeta, cols: &[&str], parent: &str, parent_cols: &[&str]) {
        t.foreign_keys.push(ForeignKeyMeta {
            name: format!("{}_{}_fkey", t.name, cols.join("_")),
            columns: cols.iter().map(|s| s.to_string()).collect(),
            referenced_namespace: Some("public".to_string()),
            referenced_table: parent.to_string(),
            referenced_columns: parent_cols.iter().map(|s| s.to_string()).collect(),
            on_delete: None,
            on_update: None,
        });
    }

    /// customers(id, email unique) ← orders(id, customer_id fk, number, created_at)
    /// ← order_items(id, order_id fk without index, sku); payments(id, order_id, unindexed
    /// and undeclared).
    pub fn shop() -> Vec<TableMeta> {
        let mut customers = table(
            "customers",
            vec![
                col("id", "bigint"),
                col("email", "character varying"),
                col("password_hash", "text"),
                col("created_at", "timestamp with time zone"),
            ],
            &["id"],
        );
        index(&mut customers, &["email"], true);
        let mut orders = table(
            "orders",
            vec![
                col("id", "bigint"),
                col("customer_id", "bigint"),
                col("number", "text"),
                col("status", "text"),
                col("created_at", "timestamp with time zone"),
            ],
            &["id"],
        );
        fk(&mut orders, &["customer_id"], "customers", &["id"]);
        index(&mut orders, &["customer_id"], false);
        let mut items = table(
            "order_items",
            vec![
                col("id", "integer"),
                col("order_id", "bigint"),
                col("sku", "text"),
            ],
            &["id"],
        );
        fk(&mut items, &["order_id"], "orders", &["id"]);
        let payments = table(
            "payments",
            vec![
                col("id", "uuid"),
                col("order_id", "bigint"),
                col("paid_at", "timestamp without time zone"),
            ],
            &["id"],
        );
        vec![customers, orders, items, payments]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_limits_are_tighter_and_never_exceed_the_connection_timeout() {
        let prod = Limits::for_environment(Environment::Production, 60);
        assert_eq!(prod.timeout_secs, 10);
        assert_eq!(
            Limits::for_environment(Environment::Dev, 60).timeout_secs,
            30
        );
        assert_eq!(Limits::for_environment(Environment::Dev, 8).timeout_secs, 8);
        assert_eq!(
            Limits::for_environment(Environment::Local, 1).timeout_secs,
            5
        );
    }

    #[test]
    fn display_names_hide_sqlite_main() {
        assert_eq!(TableKey::new("main", "orders").display(), "orders");
        assert_eq!(TableKey::new("public", "orders").display(), "public.orders");
    }

    #[test]
    fn display_sql_lists_parameters() {
        let q = TraceQuery {
            sql: "SELECT * FROM \"orders\" WHERE \"id\" = $1::text::bigint LIMIT 11".to_string(),
            params: vec![TypedValue::Text("42".to_string())],
            param_columns: vec!["id".to_string()],
            row_limit: 10,
        };
        assert!(q.display_sql().ends_with("-- $1 = '42'"));
    }

    #[test]
    fn display_sql_redacts_values_bound_for_secret_columns() {
        let q = TraceQuery {
            sql: "SELECT * FROM \"sessions\" WHERE \"token\" = $1::text LIMIT 11".to_string(),
            params: vec![TypedValue::Text("s3cr3t-session".to_string())],
            param_columns: vec!["token".to_string()],
            row_limit: 10,
        };
        let shown = q.display_sql();
        assert!(shown.ends_with("-- $1 = [redacted]"), "{shown}");
        assert!(!shown.contains("s3cr3t"));
    }
}
