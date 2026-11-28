use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::ai::{AgentKind, AiSettings};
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
    /// Who started the query. `None` for entries recorded before this was tracked.
    #[serde(default)]
    pub source: Option<QuerySource>,
    /// Whether the SQL only reads or may write, classified when the query was recorded.
    /// `None` for entries recorded before this was tracked.
    #[serde(default)]
    pub access: Option<QueryAccess>,
}

/// Who started a recorded query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "agent", rename_all = "snake_case")]
pub enum QuerySource {
    /// The person using the app, from the SQL editor or another manual action.
    User,
    /// A plan step proposed by a local agent and run by the app.
    Agent(AgentKind),
    /// A bounded read planned by Record trace (lookup or a followed relation).
    Trace,
}

impl QuerySource {
    /// Short label for Activity, e.g. `You` or `Claude Code`.
    pub fn label(&self) -> &'static str {
        match self {
            Self::User => "You",
            Self::Agent(kind) => kind.label(),
            Self::Trace => "Record trace",
        }
    }

    pub fn is_agent(&self) -> bool {
        matches!(self, Self::Agent(_))
    }
}

/// Whether a recorded query only read data or may have changed data, schema, or server state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryAccess {
    Read,
    Write,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_entries_without_source_or_access_still_load() {
        let json = r#"{
            "id": "00000000-0000-0000-0000-000000000001",
            "profile_id": "00000000-0000-0000-0000-000000000002",
            "profile_name": "orders-db",
            "executed_at": "2026-11-27T14:05:00Z",
            "duration_ms": 42,
            "status": "completed",
            "rows_affected_or_returned": 7,
            "statement_hash": "abc",
            "sql_text": null,
            "favourite": false
        }"#;
        let entry: QueryHistoryEntry = serde_json::from_str(json).unwrap();
        assert_eq!(entry.source, None);
        assert_eq!(entry.access, None);
    }

    #[test]
    fn query_sources_round_trip_and_label() {
        for source in [
            QuerySource::User,
            QuerySource::Agent(AgentKind::CodexCli),
            QuerySource::Trace,
        ] {
            let json = serde_json::to_string(&source).unwrap();
            assert_eq!(serde_json::from_str::<QuerySource>(&json).unwrap(), source);
        }
        assert_eq!(QuerySource::User.label(), "You");
        assert_eq!(
            QuerySource::Agent(AgentKind::ClaudeCode).label(),
            "Claude Code"
        );
        assert!(QuerySource::Agent(AgentKind::OpenCode).is_agent());
        assert!(!QuerySource::Trace.is_agent());
        assert_eq!(QuerySource::Trace.label(), "Record trace");
        assert_eq!(
            serde_json::to_string(&QuerySource::Trace).unwrap(),
            r#"{"kind":"trace"}"#
        );
        assert_eq!(
            serde_json::to_string(&QueryAccess::Write).unwrap(),
            "\"write\""
        );
    }
}
