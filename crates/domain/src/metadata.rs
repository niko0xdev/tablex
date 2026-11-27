use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineCapabilities {
    pub transactions: bool,
    pub transactional_ddl: bool,
    pub query_cancel: bool,
    pub multiple_results: bool,
    pub explain: bool,
    pub schemas: bool,
    pub editable_views: bool,
    pub returning_clause: bool,
    pub iam_auth: bool,
    pub tls: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamespaceMeta {
    pub name: String,
    pub is_system: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SchemaObjectKind {
    Table,
    View,
    MaterializedView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaObject {
    pub namespace: String,
    pub name: String,
    pub kind: SchemaObjectKind,
    pub approx_row_count: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnSchema {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub default_expr: Option<String>,
    pub is_primary_key: bool,
    pub is_unique: bool,
    pub comment: Option<String>,
    pub ordinal: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexMeta {
    pub name: String,
    pub columns: Vec<String>,
    pub is_unique: bool,
    pub is_primary: bool,
    pub definition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForeignKeyMeta {
    pub name: String,
    pub columns: Vec<String>,
    pub referenced_namespace: Option<String>,
    pub referenced_table: String,
    pub referenced_columns: Vec<String>,
    pub on_delete: Option<String>,
    pub on_update: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableMeta {
    pub namespace: String,
    pub name: String,
    pub kind: SchemaObjectKind,
    pub columns: Vec<ColumnSchema>,
    pub primary_key_columns: Vec<String>,
    pub indexes: Vec<IndexMeta>,
    pub foreign_keys: Vec<ForeignKeyMeta>,
    pub ddl: Option<String>,
    pub ddl_warning: Option<String>,
    /// True when SQLite table has an implicit safe `_rowid_` fallback (no PK and not WITHOUT ROWID).
    pub supports_rowid_fallback: bool,
}

impl TableMeta {
    /// Returns the stable unique key columns used for safe editing (PK preferred, else non-null unique index).
    pub fn stable_key_columns(&self) -> Option<Vec<String>> {
        if !self.primary_key_columns.is_empty() {
            return Some(self.primary_key_columns.clone());
        }
        for idx in &self.indexes {
            if idx.is_unique && !idx.columns.is_empty() {
                let all_not_null = idx.columns.iter().all(|col_name| {
                    self.columns
                        .iter()
                        .find(|c| &c.name == col_name)
                        .is_some_and(|c| !c.nullable)
                });
                if all_not_null {
                    return Some(idx.columns.clone());
                }
            }
        }
        if self.supports_rowid_fallback {
            return Some(vec!["rowid".to_string()]);
        }
        None
    }
}
