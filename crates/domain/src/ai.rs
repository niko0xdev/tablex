//! Settings and identifiers for the local AI agent integration.
//!
//! Database Studio never talks to a model provider directly. It hands a prompt (schema only,
//! never credentials) to an agent CLI the user already installed and signed in to, and the
//! app itself executes the SQL steps the user approves.

use serde::{Deserialize, Serialize};

/// A local agent command-line tool that Database Studio can delegate planning to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    ClaudeCode,
    CodexCli,
    OpenCode,
    GeminiCli,
    Pi,
    Goose,
}

impl AgentKind {
    /// Every supported agent, in the order they are offered in the UI.
    pub const ALL: [AgentKind; 6] = [
        AgentKind::ClaudeCode,
        AgentKind::CodexCli,
        AgentKind::OpenCode,
        AgentKind::GeminiCli,
        AgentKind::Pi,
        AgentKind::Goose,
    ];

    /// Human-readable product name.
    pub fn label(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::CodexCli => "Codex CLI",
            Self::OpenCode => "OpenCode",
            Self::GeminiCli => "Gemini CLI",
            Self::Pi => "Pi",
            Self::Goose => "Goose",
        }
    }

    /// Executable file name looked up on disk.
    pub fn binary_name(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::CodexCli => "codex",
            Self::OpenCode => "opencode",
            Self::GeminiCli => "gemini",
            Self::Pi => "pi",
            Self::Goose => "goose",
        }
    }

    /// Two-letter monogram for compact badges (never the only status signal).
    pub fn monogram(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "CC",
            Self::CodexCli => "CX",
            Self::OpenCode => "OC",
            Self::GeminiCli => "GM",
            Self::Pi => "PI",
            Self::Goose => "GS",
        }
    }
}

/// How proposed plan steps are executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentMode {
    /// Every step waits for explicit user approval.
    #[default]
    Plan,
    /// Read steps run automatically; write steps still need explicit approval.
    Act,
}

impl AgentMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Plan => "Plan",
            Self::Act => "Act",
        }
    }
}

/// User preferences for the AI agent integration. Contains no secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    /// Preferred agent; `None` means "first detected".
    pub default_agent: Option<AgentKind>,
    pub default_mode: AgentMode,
    /// When true, a limited sample of result rows may be sent to the agent for summaries.
    pub share_result_rows: bool,
    /// Maximum rows per step shared with the agent when `share_result_rows` is enabled.
    pub result_row_limit: usize,
    /// Per-request timeout for the agent process, in seconds.
    pub timeout_secs: u64,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            default_agent: None,
            default_mode: AgentMode::Plan,
            share_result_rows: false,
            result_row_limit: 50,
            timeout_secs: 180,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppSettings;

    #[test]
    fn agent_kind_metadata_is_consistent() {
        assert_eq!(AgentKind::ALL.len(), 6);
        for kind in AgentKind::ALL {
            assert!(!kind.label().is_empty());
            assert_eq!(kind.monogram().len(), 2);
            let json = serde_json::to_string(&kind).unwrap();
            let back: AgentKind = serde_json::from_str(&json).unwrap();
            assert_eq!(back, kind);
        }
        assert_eq!(
            serde_json::to_string(&AgentKind::ClaudeCode).unwrap(),
            "\"claude_code\""
        );
        assert_eq!(AgentKind::GeminiCli.binary_name(), "gemini");
        assert_eq!(AgentKind::Pi.binary_name(), "pi");
        assert_eq!(AgentKind::Goose.binary_name(), "goose");
        assert_eq!(
            serde_json::to_string(&AgentKind::Goose).unwrap(),
            "\"goose\""
        );
        assert_eq!(AgentKind::CodexCli.label(), "Codex CLI");
    }

    #[test]
    fn ai_settings_defaults_are_conservative() {
        let s = AiSettings::default();
        assert_eq!(s.default_mode, AgentMode::Plan);
        assert!(!s.share_result_rows);
        assert_eq!(s.result_row_limit, 50);
        assert_eq!(s.timeout_secs, 180);
        assert_eq!(s.default_agent, None);
        assert_eq!(serde_json::to_string(&AgentMode::Act).unwrap(), "\"act\"");
    }

    #[test]
    fn app_settings_without_ai_field_load_with_defaults() {
        let legacy = r#"{
            "theme": "dark",
            "density": "comfortable",
            "reduced_motion": false,
            "default_page_size": 250,
            "preview_row_cap": 10000,
            "preview_byte_cap_mb": 32,
            "max_connections_per_profile": 4,
            "max_active_profiles": 20,
            "history_retention_days": 30,
            "persist_sql_drafts": true,
            "safe_csv_formula_guard": true,
            "strict_prod_readonly": true
        }"#;
        let settings: AppSettings = serde_json::from_str(legacy).unwrap();
        assert_eq!(settings.default_page_size, 250);
        assert_eq!(settings.ai, AiSettings::default());
    }

    #[test]
    fn partial_ai_settings_fill_missing_fields() {
        let s: AiSettings =
            serde_json::from_str(r#"{"default_agent":"codex_cli","default_mode":"act"}"#).unwrap();
        assert_eq!(s.default_agent, Some(AgentKind::CodexCli));
        assert_eq!(s.default_mode, AgentMode::Act);
        assert_eq!(s.timeout_secs, 180);
    }
}
