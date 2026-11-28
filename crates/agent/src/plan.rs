//! Plan parsing, SQL access classification, and the per-step execution policy.
//!
//! Classification is deliberately conservative: anything that is not clearly a single read-only
//! statement is treated as a write. It is an advisory UI policy layered on top of the engine's
//! own read-only enforcement, never a replacement for it.

use ds_domain::{AgentMode, Environment};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::AgentError;

/// Whether a statement only reads, or may change data, schema, locks, or server state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepAccess {
    Read,
    Write,
}

/// One SQL step proposed by the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanStep {
    /// Zero-based position in [`AgentPlan::steps`].
    pub index: usize,
    pub title: String,
    pub sql: String,
    pub rationale: Option<String>,
    pub access: StepAccess,
    /// Advisory warning from `ds_db_core::analyze_destructive_sql`.
    pub destructive_reason: Option<String>,
}

impl PlanStep {
    /// Builds a step, classifying its access and destructive risk from the SQL text.
    pub fn new(index: usize, title: String, sql: String, rationale: Option<String>) -> Self {
        let access = classify_sql_access(&sql);
        let destructive_reason = destructive_reason(&sql);
        Self {
            index,
            title,
            sql,
            rationale,
            access,
            destructive_reason,
        }
    }
}

/// A parsed agent reply.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentPlan {
    pub summary: String,
    pub answer: Option<String>,
    pub steps: Vec<PlanStep>,
    pub follow_ups: Vec<String>,
}

/// A parsed reply to a summary prompt.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSummary {
    pub answer: String,
    pub follow_ups: Vec<String>,
}

/// What the UI may do with a step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "policy")]
pub enum StepPolicy {
    /// Runs without a further click (Act mode, read step, non-production).
    AutoRun,
    /// Waits for the user to approve it.
    NeedsApproval,
    /// Cannot be approved on this connection.
    Blocked { reason: String },
}

/// The mode actually applied: production connections always use Plan mode.
pub fn effective_mode(requested: AgentMode, env: Environment) -> AgentMode {
    if env.is_production() {
        AgentMode::Plan
    } else {
        requested
    }
}

/// Decides how a step may be executed under the given mode and connection.
pub fn step_policy(
    step: &PlanStep,
    mode: AgentMode,
    env: Environment,
    readonly: bool,
) -> StepPolicy {
    match step.access {
        StepAccess::Write if env.is_production() => StepPolicy::Blocked {
            reason: "Writes are blocked on production connections. Make this change through your reviewed migration or release process instead.".to_string(),
        },
        StepAccess::Write if readonly => StepPolicy::Blocked {
            reason: "This connection profile is read-only, so write steps cannot run. Use a profile with write access if the change is intended.".to_string(),
        },
        StepAccess::Write => StepPolicy::NeedsApproval,
        StepAccess::Read => match effective_mode(mode, env) {
            AgentMode::Act => StepPolicy::AutoRun,
            AgentMode::Plan => StepPolicy::NeedsApproval,
        },
    }
}

// ---------------------------------------------------------------------------------------------
// SQL access classification
// ---------------------------------------------------------------------------------------------

/// Keywords that make an otherwise read-shaped statement (SELECT, WITH, VALUES, TABLE) a write:
/// data-modifying CTEs, `SELECT … INTO`, row locks, and embedded DDL or privilege changes.
const WRITE_KEYWORDS: &[&str] = &[
    "INSERT", "UPDATE", "DELETE", "MERGE", "UPSERT", "INTO", "CREATE", "DROP", "ALTER", "TRUNCATE",
    "GRANT", "REVOKE", "COPY", "CALL", "LOCK",
];

/// SQLite pragmas that change state even without an `=` assignment.
const SIDE_EFFECT_PRAGMAS: &[&str] = &[
    "WAL_CHECKPOINT",
    "OPTIMIZE",
    "INCREMENTAL_VACUUM",
    "SHRINK_MEMORY",
];

/// Statement keywords that can follow `EXPLAIN [options]`.
const STATEMENT_KEYWORDS: &[&str] = &[
    "SELECT", "WITH", "VALUES", "TABLE", "INSERT", "UPDATE", "DELETE", "MERGE", "REPLACE",
    "CREATE", "EXECUTE", "DECLARE",
];

/// Classifies SQL as [`StepAccess::Read`] only when it is a single statement that is clearly
/// read-only: SELECT, WITH … SELECT, EXPLAIN (without ANALYZE of a write), SHOW, DESCRIBE/DESC,
/// VALUES, TABLE, or a read-only PRAGMA. Everything else is [`StepAccess::Write`].
pub fn classify_sql_access(sql: &str) -> StepAccess {
    let standard = classify_with(sql, false);
    if standard == StepAccess::Write {
        return StepAccess::Write;
    }
    // Backslash escapes inside literals differ between dialects (MySQL vs standard SQL), and
    // either reading could hide a second statement, so both must agree on Read.
    if sql.contains('\\') && classify_with(sql, true) == StepAccess::Write {
        return StepAccess::Write;
    }
    StepAccess::Read
}

fn classify_with(sql: &str, backslash_escapes: bool) -> StepAccess {
    let statements = mask_and_split(sql, backslash_escapes);
    match statements.as_slice() {
        [single] => {
            let tokens = words(single);
            classify_tokens(&tokens, single)
        }
        _ => StepAccess::Write,
    }
}

fn classify_tokens(tokens: &[String], masked: &str) -> StepAccess {
    let Some(first) = tokens.first() else {
        return StepAccess::Write;
    };
    let has_write_keyword = || tokens.iter().any(|t| WRITE_KEYWORDS.contains(&t.as_str()));
    match first.as_str() {
        "SELECT" | "WITH" | "VALUES" | "TABLE" => {
            if has_write_keyword() {
                StepAccess::Write
            } else {
                StepAccess::Read
            }
        }
        "SHOW" | "DESCRIBE" | "DESC" => StepAccess::Read,
        "EXPLAIN" => {
            let analyses = tokens.iter().any(|t| t == "ANALYZE" || t == "ANALYSE");
            if !analyses {
                // A plain EXPLAIN plans the statement without executing it.
                return StepAccess::Read;
            }
            match tokens
                .iter()
                .skip(1)
                .position(|t| STATEMENT_KEYWORDS.contains(&t.as_str()))
            {
                Some(pos) => classify_tokens(&tokens[pos + 1..], masked),
                None => StepAccess::Write,
            }
        }
        "PRAGMA" => {
            if masked.contains('=') {
                return StepAccess::Write;
            }
            let side_effect = tokens
                .iter()
                .skip(1)
                .take(2)
                .any(|t| SIDE_EFFECT_PRAGMAS.contains(&t.as_str()));
            if side_effect {
                StepAccess::Write
            } else {
                StepAccess::Read
            }
        }
        _ => StepAccess::Write,
    }
}

/// Upper-cased identifier-like words, ignoring punctuation.
fn words(masked: &str) -> Vec<String> {
    masked
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_uppercase)
        .collect()
}

/// Removes comments, empties the contents of string literals, quoted identifiers, and dollar
/// quotes, and splits on top-level semicolons. Returns only non-blank statements.
fn mask_and_split(sql: &str, backslash_escapes: bool) -> Vec<String> {
    let chars: Vec<char> = sql.chars().collect();
    let n = chars.len();
    let mut statements = Vec::new();
    let mut current = String::new();
    let mut i = 0;
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';

    while i < n {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match c {
            '-' if next == Some('-') => {
                while i < n && chars[i] != '\n' {
                    i += 1;
                }
                current.push(' ');
            }
            '/' if next == Some('*') => {
                let mut depth = 1;
                i += 2;
                while i < n && depth > 0 {
                    if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                        depth += 1;
                        i += 2;
                    } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                current.push(' ');
            }
            '\'' | '"' | '`' => {
                let quote = c;
                current.push(quote);
                i += 1;
                while i < n {
                    let d = chars[i];
                    if backslash_escapes && quote != '`' && d == '\\' {
                        i += 2;
                        continue;
                    }
                    if d == quote {
                        if chars.get(i + 1) == Some(&quote) {
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                current.push(quote);
                i += 1;
            }
            '$' if i == 0 || !is_ident(chars[i - 1]) => {
                let mut j = i + 1;
                while j < n && is_ident(chars[j]) {
                    j += 1;
                }
                let tag_is_valid = j < n
                    && chars[j] == '$'
                    && chars.get(i + 1).is_none_or(|first| !first.is_ascii_digit());
                if tag_is_valid {
                    let tag: Vec<char> = chars[i..=j].to_vec();
                    let mut k = j + 1;
                    let mut closed = n;
                    while k + tag.len() <= n {
                        if chars[k..k + tag.len()] == tag[..] {
                            closed = k + tag.len();
                            break;
                        }
                        k += 1;
                    }
                    current.push_str("$$");
                    i = closed;
                } else {
                    current.push('$');
                    i += 1;
                }
            }
            ';' => {
                statements.push(std::mem::take(&mut current));
                i += 1;
            }
            _ => {
                current.push(c);
                i += 1;
            }
        }
    }
    statements.push(current);
    statements
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .collect()
}

fn destructive_reason(sql: &str) -> Option<String> {
    mask_and_split(sql, false)
        .iter()
        // The detector looks for " WHERE " with spaces; agents often put WHERE on a new line.
        .map(|stmt| stmt.split_whitespace().collect::<Vec<_>>().join(" "))
        .find_map(|stmt| ds_db_core::analyze_destructive_sql(&stmt))
        .map(|w| w.reason)
}

// ---------------------------------------------------------------------------------------------
// Reply parsing
// ---------------------------------------------------------------------------------------------

const MAX_JSON_CANDIDATES: usize = 256;
const MAX_FOLLOW_UPS: usize = 5;

/// Parses a plan reply. Tolerates Markdown fences, prose around the JSON object, nested braces
/// inside SQL strings, and missing fields. Steps with empty SQL are dropped.
pub fn parse_agent_reply(raw: &str) -> Result<AgentPlan, AgentError> {
    let map = find_reply_object(raw, &["steps", "answer"])?;

    let summary = string_field(&map, &["summary"]).unwrap_or_default();
    let answer = string_field(&map, &["answer"]).filter(|a| !a.is_empty());

    let mut steps = Vec::new();
    if let Some(Value::Array(items)) = map.get("steps") {
        for item in items {
            let (title, sql, rationale) = match item {
                Value::Object(obj) => (
                    string_field(obj, &["title", "name"]),
                    string_field(obj, &["sql", "query", "statement"]),
                    string_field(obj, &["rationale", "reason", "explanation", "why"]),
                ),
                Value::String(s) => (None, Some(s.clone()), None),
                _ => continue,
            };
            let sql = sql
                .map(|s| s.trim().trim_end_matches(';').trim_end().to_string())
                .unwrap_or_default();
            if sql.is_empty() {
                continue;
            }
            let index = steps.len();
            let title = title
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| format!("Step {}", index + 1));
            let rationale = rationale.filter(|r| !r.is_empty());
            steps.push(PlanStep::new(index, title, sql, rationale));
        }
    }

    Ok(AgentPlan {
        summary,
        answer,
        steps,
        follow_ups: follow_ups(&map),
    })
}

/// Parses a summary reply: `{"answer": str, "follow_ups": [str]}`.
pub fn parse_summary_reply(raw: &str) -> Result<AgentSummary, AgentError> {
    let map = find_reply_object(raw, &["answer"])?;
    let answer = string_field(&map, &["answer"]).unwrap_or_default();
    if answer.is_empty() {
        return Err(AgentError::InvalidReply {
            detail: "the summary reply has an empty \"answer\"".to_string(),
        });
    }
    Ok(AgentSummary {
        answer,
        follow_ups: follow_ups(&map),
    })
}

fn follow_ups(map: &Map<String, Value>) -> Vec<String> {
    [
        "follow_ups",
        "followUps",
        "follow_up_questions",
        "followups",
    ]
    .iter()
    .find_map(|k| match map.get(*k) {
        Some(Value::Array(items)) => Some(
            items
                .iter()
                .filter_map(value_to_string)
                .filter(|s| !s.is_empty())
                .take(MAX_FOLLOW_UPS)
                .collect(),
        ),
        _ => None,
    })
    .unwrap_or_default()
}

fn string_field(map: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| map.get(*k).and_then(value_to_string))
}

fn value_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Finds the first balanced JSON object (outermost first) that has at least one of `keys`.
fn find_reply_object(raw: &str, keys: &[&str]) -> Result<Map<String, Value>, AgentError> {
    let bytes = raw.as_bytes();
    let mut start = 0;
    let mut attempts = 0;
    while let Some(offset) = raw[start..].find('{') {
        let open = start + offset;
        attempts += 1;
        if attempts > MAX_JSON_CANDIDATES {
            break;
        }
        if let Some(close) = balanced_end(bytes, open)
            && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw[open..=close])
            && keys.iter().any(|k| map.contains_key(*k))
        {
            return Ok(map);
        }
        // Not a match: look inside it as well, in case the reply object is nested.
        start = open + 1;
    }
    let trimmed = raw.trim();
    let excerpt: String = trimmed.chars().take(160).collect();
    Err(AgentError::InvalidReply {
        detail: if trimmed.is_empty() {
            "the agent returned an empty reply".to_string()
        } else {
            format!(
                "no JSON object with {} was found in the reply (starts with: {excerpt:?})",
                keys.iter()
                    .map(|k| format!("\"{k}\""))
                    .collect::<Vec<_>>()
                    .join(" or ")
            )
        },
    })
}

/// Byte index of the `}` closing the object that opens at `open`, honouring JSON strings.
fn balanced_end(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate().skip(open) {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}
