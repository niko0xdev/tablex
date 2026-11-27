use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::ai::AiSettings;
use crate::query::QueryStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiDensity {
    Compact,
    Comfortable,
    Spacious,
}

impl UiDensity {
    pub fn row_height_pt(&self) -> f32 {
        match self {
            Self::Compact => 26.0,
            Self::Comfortable => 32.0,
            Self::Spacious => 40.0,
        }
    }

    pub fn control_height_pt(&self) -> f32 {
        match self {
            Self::Compact => 28.0,
            Self::Comfortable => 32.0,
            Self::Spacious => 36.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub theme: ThemeMode,
    pub density: UiDensity,
    pub reduced_motion: bool,
    pub default_page_size: usize,
    pub preview_row_cap: usize,
    pub preview_byte_cap_mb: usize,
    pub max_connections_per_profile: usize,
    pub max_active_profiles: usize,
    pub history_retention_days: u32,
    pub persist_sql_drafts: bool,
    pub safe_csv_formula_guard: bool,
    pub strict_prod_readonly: bool,
    /// Local agent preferences; absent in settings persisted before the AI integration.
    #[serde(default)]
    pub ai: AiSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            density: UiDensity::Comfortable,
            reduced_motion: false,
            default_page_size: 100,
            preview_row_cap: 10_000,
            preview_byte_cap_mb: 32,
            max_connections_per_profile: 4,
            max_active_profiles: 20,
            history_retention_days: 30,
            persist_sql_drafts: true,
            safe_csv_formula_guard: true,
            strict_prod_readonly: true,
            ai: AiSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabKind {
    Data,
    Sql,
    Structure,
    Diagnostics,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceTab {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub title: String,
    pub kind: TabKind,
    pub namespace: Option<String>,
    pub object_name: Option<String>,
    pub sql_draft: String,
    pub dirty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryHistoryEntry {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub profile_name: String,
    pub executed_at: DateTime<Utc>,
    pub duration_ms: u64,
    pub status: QueryStatus,
    pub rows_affected_or_returned: Option<u64>,
    pub statement_hash: String,
    /// `None` when profile disables SQL text persistence (e.g. Production default).
    pub sql_text: Option<String>,
    pub favourite: bool,
}
