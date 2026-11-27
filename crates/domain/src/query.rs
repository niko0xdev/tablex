use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::AppError;
use crate::value::TypedValue;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnMeta {
    pub name: String,
    pub type_name: String,
    pub nullable: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub cells: Vec<TypedValue>,
}

impl Row {
    pub fn approx_bytes(&self) -> usize {
        self.cells.iter().map(TypedValue::approx_bytes).sum()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResultBatch {
    pub job_id: Uuid,
    pub result_set_id: usize,
    pub sequence: u64,
    pub rows: Vec<Row>,
    pub byte_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryStatus {
    Queued,
    Running,
    Cancelling,
    Completed,
    Cancelled,
    Failed,
    PartialCapReached,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryMetrics {
    pub elapsed_ms: u64,
    pub rows_received: usize,
    pub affected_rows: Option<u64>,
    pub preview_capped: bool,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum QueryEvent {
    Started {
        job_id: Uuid,
        generation: u64,
        sequence: u64,
        started_at: DateTime<Utc>,
    },
    Columns {
        job_id: Uuid,
        generation: u64,
        sequence: u64,
        result_set_id: usize,
        columns: Vec<ColumnMeta>,
    },
    Batch {
        generation: u64,
        batch: ResultBatch,
    },
    Notice {
        job_id: Uuid,
        generation: u64,
        sequence: u64,
        message: String,
    },
    ResultEnd {
        job_id: Uuid,
        generation: u64,
        sequence: u64,
        result_set_id: usize,
        affected_rows: Option<u64>,
    },
    Completed {
        job_id: Uuid,
        generation: u64,
        sequence: u64,
        metrics: QueryMetrics,
    },
    Cancelled {
        job_id: Uuid,
        generation: u64,
        sequence: u64,
        metrics: QueryMetrics,
    },
    Failed {
        job_id: Uuid,
        generation: u64,
        sequence: u64,
        error: AppError,
        partial_rows: usize,
    },
    ConnectionLost {
        job_id: Uuid,
        generation: u64,
        sequence: u64,
        error: AppError,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RowKey {
    pub columns: Vec<(String, TypedValue)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum EditOp {
    Insert {
        values: Vec<(String, TypedValue)>,
    },
    Update {
        key: RowKey,
        /// Original values of edited columns for optimistic concurrency checks.
        original_values: Vec<(String, TypedValue)>,
        new_values: Vec<(String, TypedValue)>,
    },
    Delete {
        key: RowKey,
        original_values: Vec<(String, TypedValue)>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingEdit {
    pub id: Uuid,
    pub namespace: String,
    pub table: String,
    pub op: EditOp,
    pub conflict: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratedStatement {
    pub sql: String,
    pub params: Vec<TypedValue>,
    pub expected_affected_rows: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterOperator {
    Eq,
    NotEq,
    Gt,
    Gte,
    Lt,
    Lte,
    Contains,
    StartsWith,
    IsNull,
    IsNotNull,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnFilter {
    pub column: String,
    pub operator: FilterOperator,
    pub value: Option<TypedValue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableBrowseQuery {
    pub namespace: String,
    pub table: String,
    pub filters: Vec<ColumnFilter>,
    pub raw_where: Option<String>,
    pub sort_by: Option<(String, SortDirection)>,
    pub tie_breaker_columns: Vec<String>,
    pub page_size: usize,
    pub page_offset: usize,
    pub keyset_after: Option<Vec<(String, TypedValue)>>,
}
