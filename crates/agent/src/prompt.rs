//! Prompt construction. Prompts carry the question, recent conversation, and schema names only.
//! Result rows appear solely in the summary prompt, which callers use only when the user has
//! enabled `share_result_rows` (and they pass already-limited rows).

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::context::SchemaContext;

/// Maximum tables rendered into a prompt.
pub const MAX_PROMPT_TABLES: usize = 80;
/// Maximum columns rendered per table.
pub const MAX_PROMPT_COLUMNS: usize = 60;
/// Maximum earlier conversation turns included in a plan prompt.
pub const MAX_HISTORY_TURNS: usize = 8;
const MAX_TURN_CHARS: usize = 1_500;
const MAX_NAME_CHARS: usize = 128;
const MAX_CELL_CHARS: usize = 200;
const MAX_SQL_CHARS: usize = 8_000;
/// Longest editor text sent for an inline fix. Longer text would be truncated in the prompt, and
/// a whole-text replacement built from a truncated copy would lose the rest, so the UI refuses.
pub const MAX_EDITOR_FIX_CHARS: usize = MAX_SQL_CHARS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnRole {
    User,
    Assistant,
}

/// One earlier message in the conversation, given to the agent for follow-up questions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationTurn {
    pub role: TurnRole,
    pub text: String,
}

/// A finished step's result, shared with the agent only when the user opted in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepResultForSummary {
    pub title: String,
    pub sql: String,
    pub columns: Vec<String>,
    /// Already limited by the caller to `AiSettings::result_row_limit`.
    pub rows: Vec<Vec<String>>,
    /// Total rows the step produced (may exceed `rows.len()`).
    pub total_rows: usize,
}

const PLAN_CONTRACT: &str = r#"{"summary": "<one sentence describing the plan>", "answer": "<direct answer or explanation, or null>", "steps": [{"title": "<short step title>", "sql": "<exactly one SQL statement>", "rationale": "<why this step>"}], "follow_ups": ["<suggested follow-up question>"]}"#;

/// Builds the prompt asking the agent for a plan of SQL steps answering `question`.
pub fn build_plan_prompt(
    question: &str,
    schema: &SchemaContext,
    history: &[ConversationTurn],
) -> String {
    let mut p = String::with_capacity(4_096);
    p.push_str(
        "You are the SQL planning assistant inside Database Studio, a desktop database client.\n\
         You cannot execute anything and you have no access to data: you only see the schema below. \
         Database Studio shows your proposed steps to the user, who approves them before the app runs them.\n\n",
    );

    p.push_str("Rules:\n");
    let _ = writeln!(
        p,
        "- Write every statement in the {} dialect.",
        schema.dialect()
    );
    p.push_str(
        "- Use only the tables and columns listed in the schema. If something the question needs is missing, say so in \"answer\".\n\
         - Put exactly one SQL statement in each step. Do not end it with a semicolon.\n\
         - Prefer read-only SELECT or EXPLAIN statements.\n\
         - Add LIMIT 200 to exploratory reads that could return many rows.\n\
         - Never propose DROP, TRUNCATE, or ALTER unless the user explicitly asked for that change.\n\
         - Writes (INSERT, UPDATE, DELETE) must have a precise WHERE clause and are only appropriate when the user asked to change data.\n",
    );
    if schema.writes_blocked() {
        p.push_str(
            "- This connection is production or read-only: propose read-only steps only. If the user asked for a change, \
             explain in \"answer\" how to make it elsewhere (for example through a reviewed migration) instead of proposing a write.\n",
        );
    }
    p.push_str(
        "- If the question cannot be answered from this schema, return \"steps\": [] and explain why in \"answer\".\n\
         - Write \"summary\", \"answer\", and \"follow_ups\" in the same language as the user's question.\n\
         - Suggest at most three short follow-up questions.\n\n",
    );

    p.push_str("Reply with ONE JSON object only, no Markdown fences and no other text, in exactly this shape:\n");
    p.push_str(PLAN_CONTRACT);
    p.push_str("\n\n");

    render_schema(&mut p, schema);

    let recent = &history[history.len().saturating_sub(MAX_HISTORY_TURNS)..];
    if !recent.is_empty() {
        p.push_str("\nEarlier conversation (oldest first):\n");
        for turn in recent {
            let who = match turn.role {
                TurnRole::User => "User",
                TurnRole::Assistant => "Assistant",
            };
            let _ = writeln!(p, "{who}: {}", one_line(&turn.text, MAX_TURN_CHARS));
        }
    }

    p.push_str("\nUser question:\n");
    p.push_str(question.trim());
    p.push('\n');
    p
}

/// Builds the prompt asking the agent to correct one failed SQL step.
pub fn build_fix_prompt(sql: &str, error_message: &str, schema: &SchemaContext) -> String {
    let mut p = String::with_capacity(2_048);
    p.push_str(
        "You are the SQL planning assistant inside Database Studio, a desktop database client.\n\
         You cannot execute anything and you have no access to data: you only see the schema below.\n\n\
         The following statement failed. Propose a corrected version as a single step.\n",
    );
    let _ = writeln!(
        p,
        "- Use the {} dialect and only the tables and columns listed in the schema.",
        schema.dialect()
    );
    p.push_str(
        "- Keep the intent of the original statement; put exactly one statement in the step, without a trailing semicolon.\n\
         - If it cannot be fixed from this schema, return \"steps\": [] and explain why in \"answer\".\n",
    );
    if schema.writes_blocked() {
        p.push_str(
            "- This connection is production or read-only: the corrected step must be read-only.\n",
        );
    }
    p.push_str("\nReply with ONE JSON object only, no Markdown fences and no other text, in exactly this shape:\n");
    p.push_str(PLAN_CONTRACT);
    p.push_str("\n\n");
    render_schema(&mut p, schema);
    p.push_str("\nFailed statement:\n");
    p.push_str(&truncate_chars(sql.trim(), MAX_SQL_CHARS));
    p.push_str("\n\nDatabase error:\n");
    p.push_str(&one_line(error_message, MAX_TURN_CHARS));
    p.push('\n');
    p
}

/// Builds the prompt asking the agent to correct the whole SQL editor text after an error.
///
/// The reply's single step carries the complete corrected editor text (every statement and
/// comment kept, only what is needed changed) and a one-sentence explanation as its rationale.
/// Nothing is executed: the user applies the text to the editor and runs it themselves.
pub fn build_editor_fix_prompt(sql: &str, error_message: &str, schema: &SchemaContext) -> String {
    let mut p = String::with_capacity(2_048);
    p.push_str(
        "You are the SQL assistant inside Database Studio, a desktop database client.\n\
         You cannot execute anything and you have no access to data: you only see the schema below.\n\n\
         The SQL editor text below failed with the database error shown. Propose a corrected version of the WHOLE editor text.\n",
    );
    let _ = writeln!(
        p,
        "- Use the {} dialect and only the tables and columns listed in the schema.",
        schema.dialect()
    );
    p.push_str(
        "- Return exactly one step whose \"sql\" is the complete corrected editor text: keep every other statement, comment, and line break unchanged, and change only what is needed to fix the error.\n\
         - Put a one-sentence explanation of the fix in that step's \"rationale\".\n\
         - Keep the intent of the original text. If it cannot be fixed from this schema, return \"steps\": [] and explain why in \"answer\".\n",
    );
    if schema.writes_blocked() {
        p.push_str(
            "- This connection is production or read-only: do not turn reads into writes.\n",
        );
    }
    p.push_str("\nReply with ONE JSON object only, no Markdown fences and no other text, in exactly this shape:\n");
    p.push_str(PLAN_CONTRACT);
    p.push_str("\n\n");
    render_schema(&mut p, schema);
    p.push_str("\nEditor text:\n");
    p.push_str(&truncate_chars(sql.trim_end(), MAX_EDITOR_FIX_CHARS));
    p.push_str("\n\nDatabase error:\n");
    p.push_str(&one_line(error_message, MAX_TURN_CHARS));
    p.push('\n');
    p
}

/// Builds the prompt asking the agent to summarise executed results for the user.
pub fn build_summary_prompt(question: &str, results: &[StepResultForSummary]) -> String {
    let mut p = String::with_capacity(4_096);
    p.push_str(
        "You are the SQL assistant inside Database Studio. The user approved and ran the steps below; \
         a limited sample of their results is shown. Answer the user's question from these results only. \
         Do not invent numbers that are not in the results; if the sample is not enough, say so.\n\
         Write the answer and follow-up questions in the same language as the user's question.\n\n\
         Reply with ONE JSON object only, no Markdown fences and no other text, in exactly this shape:\n\
         {\"answer\": \"<answer for the user>\", \"follow_ups\": [\"<suggested follow-up question>\"]}\n\n",
    );
    let _ = writeln!(p, "User question:\n{}\n", question.trim());
    for (i, r) in results.iter().enumerate() {
        let _ = writeln!(p, "Step {}: {}", i + 1, one_line(&r.title, MAX_NAME_CHARS));
        let _ = writeln!(p, "SQL: {}", one_line(&r.sql, MAX_SQL_CHARS));
        let _ = writeln!(
            p,
            "Rows shown: {} of {}",
            r.rows.len(),
            r.total_rows.max(r.rows.len())
        );
        let header: Vec<String> = r.columns.iter().map(|c| cell(c)).collect();
        let _ = writeln!(p, "{}", header.join("\t"));
        for row in &r.rows {
            let cells: Vec<String> = row.iter().map(|c| cell(c)).collect();
            let _ = writeln!(p, "{}", cells.join("\t"));
        }
        p.push('\n');
    }
    p
}

fn render_schema(p: &mut String, schema: &SchemaContext) {
    let _ = writeln!(p, "Database engine: {}", schema.dialect());
    let _ = writeln!(
        p,
        "Connection: {} (environment: {}, read-only: {})",
        one_line(&schema.profile_name, MAX_NAME_CHARS),
        schema.environment.label(),
        if schema.readonly { "yes" } else { "no" }
    );
    let total = schema.tables.len();
    if total == 0 {
        p.push_str("Schema: no tables were provided.\n");
        return;
    }
    let shown = total.min(MAX_PROMPT_TABLES);
    if shown < total {
        let _ = writeln!(
            p,
            "Schema (truncated: showing {shown} of {total} tables; others exist but are not listed):"
        );
    } else {
        let _ = writeln!(p, "Schema ({total} tables):");
    }
    for table in schema.tables.iter().take(shown) {
        let mut header = format!(
            "- {} ({}",
            one_line(&table.qualified_name(), MAX_NAME_CHARS * 2),
            one_line(&table.kind, 32)
        );
        if let Some(rows) = table.approx_rows {
            let _ = write!(header, ", about {rows} rows");
        }
        header.push(')');
        let _ = writeln!(p, "{header}");
        if table.columns.is_empty() {
            p.push_str("    (columns not loaded)\n");
            continue;
        }
        for col in table.columns.iter().take(MAX_PROMPT_COLUMNS) {
            let mut line = format!(
                "    {} {}",
                one_line(&col.name, MAX_NAME_CHARS),
                one_line(&col.data_type, 64)
            );
            if col.is_primary_key {
                line.push_str(" PRIMARY KEY");
            }
            line.push_str(if col.nullable { " NULL" } else { " NOT NULL" });
            let _ = writeln!(p, "{line}");
        }
        if table.columns.len() > MAX_PROMPT_COLUMNS {
            let _ = writeln!(
                p,
                "    (truncated: {} more columns not shown)",
                table.columns.len() - MAX_PROMPT_COLUMNS
            );
        }
    }
}

/// Collapses control characters (including newlines) so untrusted names cannot fake prompt
/// structure, then truncates.
fn one_line(text: &str, max_chars: usize) -> String {
    let cleaned: String = text
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    truncate_chars(&cleaned, max_chars)
}

fn cell(text: &str) -> String {
    one_line(text, MAX_CELL_CHARS)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}
