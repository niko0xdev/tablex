//! Inline "Fix with agent" for the SQL editor: turning the agent's reply into a suggested
//! replacement for the editor text, and a line diff of old against new for review.
//!
//! Applying a fix only replaces the editor text; nothing here executes SQL.

use crate::plan::AgentPlan;

/// Whether a diff line is kept, removed, or added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Same,
    Removed,
    Added,
}

/// One line of a line diff. Line numbers are 1-based.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: String,
}

/// Above this many line pairs the diff falls back to "all removed, then all added" rather than
/// spending quadratic time and memory.
const MAX_DIFF_CELLS: usize = 4_000_000;

/// Line diff of `old` against `new` (longest common subsequence). Removed lines come before
/// the added lines that replace them.
pub fn diff_lines(old: &str, new: &str) -> Vec<DiffLine> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let (n, m) = (a.len(), b.len());
    let mut out = Vec::with_capacity(n + m);

    if n.saturating_mul(m) > MAX_DIFF_CELLS {
        out.extend(a.iter().enumerate().map(|(i, t)| DiffLine {
            kind: DiffKind::Removed,
            old_line: Some(i + 1),
            new_line: None,
            text: (*t).to_string(),
        }));
        out.extend(b.iter().enumerate().map(|(j, t)| DiffLine {
            kind: DiffKind::Added,
            old_line: None,
            new_line: Some(j + 1),
            text: (*t).to_string(),
        }));
        return out;
    }

    // lcs[i][j] = LCS length of a[i..] and b[j..].
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            out.push(DiffLine {
                kind: DiffKind::Same,
                old_line: Some(i + 1),
                new_line: Some(j + 1),
                text: a[i].to_string(),
            });
            i += 1;
            j += 1;
        } else if i < n && (j == m || lcs[i + 1][j] >= lcs[i][j + 1]) {
            out.push(DiffLine {
                kind: DiffKind::Removed,
                old_line: Some(i + 1),
                new_line: None,
                text: a[i].to_string(),
            });
            i += 1;
        } else {
            out.push(DiffLine {
                kind: DiffKind::Added,
                old_line: None,
                new_line: Some(j + 1),
                text: b[j].to_string(),
            });
            j += 1;
        }
    }
    out
}

/// A suggested replacement for the whole editor text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorFix {
    /// Short explanation from the agent.
    pub explanation: String,
    /// The corrected editor text.
    pub new_sql: String,
}

impl EditorFix {
    /// Only the changed lines of the diff against `old`.
    pub fn changes(&self, old: &str) -> Vec<DiffLine> {
        diff_lines(old, &self.new_sql)
            .into_iter()
            .filter(|l| l.kind != DiffKind::Same)
            .collect()
    }
}

/// Turns a reply to `build_editor_fix_prompt` into a suggested fix for `original`.
///
/// `Err` carries a user-facing reason when the agent proposed nothing usable: no step, or the
/// same text back.
pub fn editor_fix_from_plan(plan: &AgentPlan, original: &str) -> Result<EditorFix, String> {
    let Some(first) = plan.steps.first() else {
        let why = plan
            .answer
            .clone()
            .filter(|a| !a.trim().is_empty())
            .or_else(|| Some(plan.summary.clone()).filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| "The agent did not propose a fix.".to_string());
        return Err(why);
    };
    let mut new_sql = if plan.steps.len() == 1 {
        first.sql.clone()
    } else {
        plan.steps
            .iter()
            .map(|s| format!("{};", s.sql))
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    // Plan parsing drops a trailing semicolon; keep the editor's own ending.
    if original.trim_end().ends_with(';') && !new_sql.trim_end().ends_with(';') {
        new_sql.push(';');
    }
    if original.ends_with('\n') && !new_sql.ends_with('\n') {
        new_sql.push('\n');
    }
    if new_sql.trim() == original.trim() {
        return Err("The agent returned the same SQL, so it did not find a fix.".to_string());
    }
    let explanation = first
        .rationale
        .clone()
        .filter(|r| !r.trim().is_empty())
        .or_else(|| Some(plan.summary.clone()).filter(|s| !s.trim().is_empty()))
        .or_else(|| plan.answer.clone().filter(|a| !a.trim().is_empty()))
        .unwrap_or_else(|| "The agent proposed a corrected version.".to_string());
    Ok(EditorFix {
        explanation,
        new_sql,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::PlanStep;

    fn plan_with(sql: &str, rationale: Option<&str>) -> AgentPlan {
        AgentPlan {
            summary: "Fix the typo".to_string(),
            answer: None,
            steps: vec![PlanStep::new(
                0,
                "Fixed".to_string(),
                sql.to_string(),
                rationale.map(str::to_string),
            )],
            follow_ups: Vec::new(),
        }
    }

    #[test]
    fn diff_marks_only_the_changed_line() {
        let old = "SELECT\n  regoin,\n  count(*)\nFROM orders";
        let new = "SELECT\n  region,\n  count(*)\nFROM orders";
        let diff = diff_lines(old, new);
        assert_eq!(diff.len(), 5);
        let changed: Vec<_> = diff.iter().filter(|l| l.kind != DiffKind::Same).collect();
        assert_eq!(changed.len(), 2);
        assert_eq!(changed[0].kind, DiffKind::Removed);
        assert_eq!(changed[0].old_line, Some(2));
        assert_eq!(changed[0].text, "  regoin,");
        assert_eq!(changed[1].kind, DiffKind::Added);
        assert_eq!(changed[1].new_line, Some(2));
        assert_eq!(changed[1].text, "  region,");
    }

    #[test]
    fn diff_handles_insertions_deletions_and_empty_text() {
        let diff = diff_lines("a\nb\nc", "a\nc\nd");
        let kinds: Vec<_> = diff.iter().map(|l| (l.kind, l.text.as_str())).collect();
        assert_eq!(
            kinds,
            vec![
                (DiffKind::Same, "a"),
                (DiffKind::Removed, "b"),
                (DiffKind::Same, "c"),
                (DiffKind::Added, "d"),
            ]
        );
        assert!(diff_lines("", "").is_empty());
        assert_eq!(diff_lines("", "x")[0].kind, DiffKind::Added);
        assert_eq!(diff_lines("x", "")[0].kind, DiffKind::Removed);
    }

    #[test]
    fn fix_keeps_the_editor_ending_and_explanation() {
        let original = "SELECT regoin FROM orders;\n";
        let fix = editor_fix_from_plan(
            &plan_with(
                "SELECT region FROM orders",
                Some("regoin is a typo for region."),
            ),
            original,
        )
        .unwrap();
        assert_eq!(fix.new_sql, "SELECT region FROM orders;\n");
        assert_eq!(fix.explanation, "regoin is a typo for region.");
        assert_eq!(fix.changes(original).len(), 2);

        let no_rationale =
            editor_fix_from_plan(&plan_with("SELECT region FROM orders", None), original).unwrap();
        assert_eq!(no_rationale.explanation, "Fix the typo");
    }

    #[test]
    fn no_step_or_same_sql_is_not_a_fix() {
        let empty = AgentPlan {
            summary: String::new(),
            answer: Some("The column does not exist in this schema.".to_string()),
            steps: Vec::new(),
            follow_ups: Vec::new(),
        };
        assert_eq!(
            editor_fix_from_plan(&empty, "SELECT 1").unwrap_err(),
            "The column does not exist in this schema."
        );
        assert!(
            editor_fix_from_plan(&plan_with("SELECT 1", None), "SELECT 1;")
                .unwrap_err()
                .contains("same SQL")
        );
    }
}
