//! Schema-only context handed to the agent. Contains names and types, never row data,
//! never credentials, and never column comments or defaults (which could carry data).

use ds_domain::{EngineKind, Environment, SchemaObject, SchemaObjectKind, TableMeta};
use serde::{Deserialize, Serialize};

/// Everything the agent may know about the connection it is planning for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaContext {
    pub profile_name: String,
    pub engine: EngineKind,
    pub environment: Environment,
    pub readonly: bool,
    pub tables: Vec<TableContext>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableContext {
    pub namespace: String,
    pub name: String,
    /// `table`, `view`, or `materialized view`.
    pub kind: String,
    pub approx_rows: Option<i64>,
    pub columns: Vec<ColumnContext>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnContext {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub is_primary_key: bool,
}

fn kind_label(kind: SchemaObjectKind) -> String {
    match kind {
        SchemaObjectKind::Table => "table",
        SchemaObjectKind::View => "view",
        SchemaObjectKind::MaterializedView => "materialized view",
    }
    .to_string()
}

impl TableContext {
    /// Builds a column-less entry from a schema browser listing.
    pub fn from_schema_object(obj: &SchemaObject) -> Self {
        Self {
            namespace: obj.namespace.clone(),
            name: obj.name.clone(),
            kind: kind_label(obj.kind),
            approx_rows: obj.approx_row_count,
            columns: Vec::new(),
        }
    }

    /// Builds an entry with columns from fully introspected table metadata.
    pub fn from_table_meta(meta: &TableMeta) -> Self {
        let mut columns: Vec<_> = meta.columns.iter().collect();
        columns.sort_by_key(|c| c.ordinal);
        Self {
            namespace: meta.namespace.clone(),
            name: meta.name.clone(),
            kind: kind_label(meta.kind),
            approx_rows: None,
            columns: columns
                .into_iter()
                .map(|c| ColumnContext {
                    name: c.name.clone(),
                    data_type: c.data_type.clone(),
                    nullable: c.nullable,
                    is_primary_key: c.is_primary_key
                        || meta.primary_key_columns.iter().any(|pk| pk == &c.name),
                })
                .collect(),
        }
    }

    /// `namespace.name`, or just `name` for SQLite's `main` and empty namespaces.
    pub fn qualified_name(&self) -> String {
        if self.namespace.is_empty() || self.namespace == "main" {
            self.name.clone()
        } else {
            format!("{}.{}", self.namespace, self.name)
        }
    }
}

impl SchemaContext {
    /// SQL dialect name used in prompts.
    pub fn dialect(&self) -> &'static str {
        match self.engine {
            EngineKind::Postgres => "PostgreSQL",
            EngineKind::Mysql => "MySQL 8",
            EngineKind::MariaDb => "MariaDB (MySQL 8 compatible)",
            EngineKind::Sqlite => "SQLite",
        }
    }

    /// True when the policy forbids write steps for this connection.
    pub fn writes_blocked(&self) -> bool {
        self.readonly || self.environment.is_production()
    }
}
