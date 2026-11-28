//! Settings and identifiers for the local AI agent integration.
//!
//! Database Studio never talks to a model provider directly. It hands a prompt (schema only,
//! never credentials) to an agent CLI the user already installed and signed in to, and the
//! app itself executes the SQL steps the user approves.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Longest model name accepted in settings.
pub const MODEL_NAME_MAX_LEN: usize = 128;

/// A local agent command-line tool that Database Studio can delegate planning to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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

    /// How this agent's CLI names a model, shown under the model field in Settings.
    pub fn model_hint(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "An alias such as `sonnet` or `opus`, or a full model ID.",
            Self::CodexCli => "A model ID your Codex sign-in can use.",
            Self::OpenCode => "`provider/model`, as listed by `opencode models`.",
            Self::GeminiCli => "A Gemini model ID.",
            Self::Pi => "`provider/id` or a pattern, as listed by `pi --list-models`.",
            Self::Goose => "A model of the provider set in `goose configure`.",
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
    /// Model chosen for each agent; an agent without an entry uses its own default.
    pub agent_models: BTreeMap<AgentKind, String>,
}

impl AiSettings {
    /// The model chosen for `kind`, if any.
    pub fn model_for(&self, kind: AgentKind) -> Option<&str> {
        self.agent_models.get(&kind).map(String::as_str)
    }
}

/// Checks a model name typed in Settings. Empty means "the agent's default" (`Ok(None)`).
///
/// Names travel as a separate argument (never through a shell), but are still limited to the
/// characters model IDs use and may not start with `-`, so a name can never become a flag.
pub fn normalise_model_name(input: &str) -> Result<Option<String>, &'static str> {
    let name = input.trim();
    if name.is_empty() {
        return Ok(None);
    }
    if name.len() > MODEL_NAME_MAX_LEN {
        return Err("Model names are at most 128 characters.");
    }
    if name.starts_with('-') {
        return Err("A model name cannot start with a dash.");
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || "._:/@+-[]".contains(c);
    if !name.chars().all(allowed) {
        return Err("Use letters, digits, and . _ : / @ + - [ ] only.");
    }
    Ok(Some(name.to_string()))
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            default_agent: None,
            default_mode: AgentMode::Plan,
            share_result_rows: false,
            result_row_limit: 50,
            timeout_secs: 180,
            agent_models: BTreeMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppSettings;

    #[test]
    fn model_names_are_checked_before_they_reach_a_cli() {
        assert_eq!(normalise_model_name("  "), Ok(None));
        assert_eq!(
            normalise_model_name(" anthropic/claude-sonnet-4-5 "),
            Ok(Some("anthropic/claude-sonnet-4-5".to_string()))
        );
        assert_eq!(
            normalise_model_name("sonnet[1m]"),
            Ok(Some("sonnet[1m]".to_string()))
        );
        assert!(normalise_model_name("--dangerously-skip-permissions").is_err());
        assert!(normalise_model_name("gpt-5; rm -rf ~").is_err());
        assert!(normalise_model_name("model name").is_err());
        assert!(normalise_model_name(&"m".repeat(129)).is_err());
    }

    #[test]
    fn agent_models_round_trip_and_default_to_empty() {
        let mut ai = AiSettings::default();
        assert_eq!(ai.model_for(AgentKind::Pi), None);
        ai.agent_models
            .insert(AgentKind::Goose, "gpt-4o".to_string());
        let json = serde_json::to_string(&ai).unwrap();
        assert!(json.contains("\"goose\":\"gpt-4o\""));
        let back: AiSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.model_for(AgentKind::Goose), Some("gpt-4o"));
        let legacy: AiSettings = serde_json::from_str("{\"timeout_secs\":60}").unwrap();
        assert!(legacy.agent_models.is_empty());
    }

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
