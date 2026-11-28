//! Facts for the write review dialog: what kind of write a step is, which object it targets,
//! whether it is destructive (and so needs the target typed to confirm), and how to read a
//! PostgreSQL row estimate from `EXPLAIN (FORMAT JSON)` output.
//!
//! Like the access classification in `plan`, this is an advisory UI layer. It never decides
//! whether a write may run; the step policy and the engine's read-only enforcement do that.

use ds_domain::{EngineKind, TypedValue};
use serde_json::Value;

/// What the review dialog shows about a write step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteFacts {
    /// Upper-case statement kind, for example `UPDATE`, `DELETE`, or `DROP TABLE`.
    pub verb: String,
    /// The object the statement writes to, as written (quotes removed), for example
    /// `public.customers`.
    pub target: Option<String>,
    /// Non-empty statements in the step.
    pub statements: usize,
    /// Why the statement needs typed confirmation, when it is destructive.
    pub destructive: Option<String>,
}

/// Statement kinds PostgreSQL can plan with `EXPLAIN` without executing them.
const ESTIMABLE_VERBS: &[&str] = &["UPDATE", "DELETE", "INSERT", "MERGE"];

impl WriteFacts {
    /// `Write · UPDATE`, or `Write · 2 statements` for multi-statement steps.
    pub fn kind_label(&self) -> String {
        if self.statements > 1 {
            format!("Write · {} statements", self.statements)
        } else {
            format!("Write · {}", self.verb)
        }
    }

    /// The last component of the target (`customers` for `public.customers`).
    pub fn target_table(&self) -> Option<&str> {
        self.target
            .as_deref()
            .map(|t| t.rsplit('.').next().unwrap_or(t))
    }

    /// What the user must type to enable a destructive run: the target table name, or the
    /// statement keyword when no target could be read. `None` for non-destructive writes.
    pub fn confirm_word(&self) -> Option<String> {
        self.destructive.as_ref()?;
        Some(
            self.target_table()
                .map(str::to_string)
                .unwrap_or_else(|| self.verb.split(' ').next().unwrap_or("").to_string()),
        )
    }

    /// Label for the run button, naming the action.
    pub fn action_label(&self) -> String {
        if self.destructive.is_none() {
            return "Run change".to_string();
        }
        match self.verb.as_str() {
            "DELETE" => "Delete rows".to_string(),
            "UPDATE" => "Update every row".to_string(),
            "TRUNCATE" => "Empty table".to_string(),
            "ALTER TABLE" => "Alter table".to_string(),
            v if v.starts_with("DROP ") => {
                format!("Drop {}", v.trim_start_matches("DROP ").to_lowercase())
            }
            _ => "Run change".to_string(),
        }
    }

    /// True when a row estimate can be asked for without executing the write.
    pub fn estimable(&self) -> bool {
        self.statements == 1 && ESTIMABLE_VERBS.contains(&self.verb.as_str())
    }
}

/// True when `typed` matches the confirmation word (surrounding spaces and ASCII case ignored).
pub fn confirmation_matches(typed: &str, word: &str) -> bool {
    let typed = typed.trim();
    !typed.is_empty() && typed.eq_ignore_ascii_case(word.trim())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    /// A bare word, original spelling.
    Word(String),
    /// A quoted identifier's contents.
    Quoted(String),
    /// A string literal or dollar-quoted body (contents dropped).
    Literal,
    Punct(char),
}

#[derive(Debug, Clone)]
struct Lexed {
    tok: Tok,
    /// Parenthesis depth at the token.
    depth: usize,
}

#[derive(Debug, Clone)]
struct Statement {
    tokens: Vec<Lexed>,
    /// Byte range of the statement in the source, without the terminating semicolon.
    start: usize,
    end: usize,
}

fn push_tok(tokens: &mut Vec<Lexed>, start: &mut Option<usize>, tok: Tok, depth: usize, at: usize) {
    if start.is_none() {
        *start = Some(at);
    }
    tokens.push(Lexed { tok, depth });
}

/// Splits `sql` into statements of tokens, skipping comments and honouring quotes and
/// PostgreSQL dollar quotes. Blank statements are dropped.
fn lex_statements(sql: &str) -> Vec<Statement> {
    let chars: Vec<(usize, char)> = sql.char_indices().collect();
    let n = chars.len();
    let byte_at = |i: usize| chars.get(i).map_or(sql.len(), |(b, _)| *b);
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';

    let mut out = Vec::new();
    let mut tokens: Vec<Lexed> = Vec::new();
    let mut depth = 0usize;
    let mut start: Option<usize> = None;
    // Byte just after the last token of the current statement.
    let mut last_end = 0usize;
    let mut i = 0;

    while i < n {
        let (b, c) = chars[i];
        let next = chars.get(i + 1).map(|(_, c)| *c);
        match c {
            c if c.is_whitespace() => i += 1,
            '-' if next == Some('-') => {
                while i < n && chars[i].1 != '\n' {
                    i += 1;
                }
            }
            '/' if next == Some('*') => {
                let mut nest = 1;
                i += 2;
                while i < n && nest > 0 {
                    if chars[i].1 == '/' && chars.get(i + 1).map(|x| x.1) == Some('*') {
                        nest += 1;
                        i += 2;
                    } else if chars[i].1 == '*' && chars.get(i + 1).map(|x| x.1) == Some('/') {
                        nest -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
            }
            '\'' | '"' | '`' => {
                let quote = c;
                let mut text = String::new();
                i += 1;
                while i < n {
                    let d = chars[i].1;
                    if d == quote {
                        if chars.get(i + 1).map(|x| x.1) == Some(quote) {
                            text.push(d);
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    text.push(d);
                    i += 1;
                }
                i = (i + 1).min(n);
                let tok = if quote == '\'' {
                    Tok::Literal
                } else {
                    Tok::Quoted(text)
                };
                push_tok(&mut tokens, &mut start, tok, depth, b);
                last_end = byte_at(i);
            }
            '$' if !matches!(i.checked_sub(1).map(|p| chars[p].1), Some(p) if is_word(p)) => {
                // `$tag$ … $tag$` or `$$ … $$`; a bare `$1` parameter is a word.
                let mut j = i + 1;
                while j < n && (chars[j].1.is_alphanumeric() || chars[j].1 == '_') {
                    j += 1;
                }
                let tag_ok = j < n
                    && chars[j].1 == '$'
                    && chars.get(i + 1).is_none_or(|x| !x.1.is_ascii_digit());
                if tag_ok {
                    let tag: Vec<char> = chars[i..=j].iter().map(|x| x.1).collect();
                    let mut k = j + 1;
                    let mut closed = n;
                    while k + tag.len() <= n {
                        if chars[k..k + tag.len()]
                            .iter()
                            .map(|x| x.1)
                            .eq(tag.iter().copied())
                        {
                            closed = k + tag.len();
                            break;
                        }
                        k += 1;
                    }
                    push_tok(&mut tokens, &mut start, Tok::Literal, depth, b);
                    i = closed;
                } else {
                    let mut word = String::new();
                    while i < n && is_word(chars[i].1) {
                        word.push(chars[i].1);
                        i += 1;
                    }
                    push_tok(&mut tokens, &mut start, Tok::Word(word), depth, b);
                }
                last_end = byte_at(i);
            }
            ';' if depth == 0 => {
                if let Some(s) = start.take() {
                    out.push(Statement {
                        tokens: std::mem::take(&mut tokens),
                        start: s,
                        end: last_end,
                    });
                }
                i += 1;
            }
            c if is_word(c) => {
                let mut word = String::new();
                while i < n && is_word(chars[i].1) {
                    word.push(chars[i].1);
                    i += 1;
                }
                push_tok(&mut tokens, &mut start, Tok::Word(word), depth, b);
                last_end = byte_at(i);
            }
            '(' => {
                push_tok(&mut tokens, &mut start, Tok::Punct('('), depth, b);
                depth += 1;
                i += 1;
                last_end = byte_at(i);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                push_tok(&mut tokens, &mut start, Tok::Punct(')'), depth, b);
                i += 1;
                last_end = byte_at(i);
            }
            other => {
                push_tok(&mut tokens, &mut start, Tok::Punct(other), depth, b);
                i += 1;
                last_end = byte_at(i);
            }
        }
    }
    if let Some(s) = start {
        out.push(Statement {
            tokens,
            start: s,
            end: last_end,
        });
    }
    out
}

fn upper_word(t: &Lexed) -> Option<String> {
    match &t.tok {
        Tok::Word(w) => Some(w.to_ascii_uppercase()),
        _ => None,
    }
}

/// Reads a possibly qualified name (`a.b.c`, quoted parts allowed) starting at `i`.
fn read_name(tokens: &[Lexed], mut i: usize) -> Option<String> {
    let mut parts = Vec::new();
    while let Some(Tok::Word(w) | Tok::Quoted(w)) = tokens.get(i).map(|t| &t.tok) {
        parts.push(w.clone());
        if matches!(tokens.get(i + 1).map(|t| &t.tok), Some(Tok::Punct('.'))) {
            i += 2;
        } else {
            break;
        }
    }
    (!parts.is_empty()).then(|| parts.join("."))
}

/// Skips the given optional keywords (in any order) from `i`.
fn skip_words(tokens: &[Lexed], mut i: usize, words: &[&str]) -> usize {
    while let Some(w) = tokens.get(i).and_then(upper_word) {
        if words.contains(&w.as_str()) {
            i += 1;
        } else {
            break;
        }
    }
    i
}

const DROP_OBJECTS: &[&str] = &[
    "TABLE",
    "VIEW",
    "INDEX",
    "SCHEMA",
    "DATABASE",
    "SEQUENCE",
    "FUNCTION",
    "PROCEDURE",
    "TYPE",
    "TRIGGER",
    "EXTENSION",
    "DOMAIN",
    "ROLE",
    "USER",
];

/// Describes the write a step performs. Works on the first statement; `statements` reports
/// how many there are.
pub fn describe_write(sql: &str) -> WriteFacts {
    let statements = lex_statements(sql);
    let count = statements.len();
    let Some(first) = statements.first() else {
        return WriteFacts {
            verb: "UNKNOWN".to_string(),
            target: None,
            statements: 0,
            destructive: None,
        };
    };
    let toks = &first.tokens;
    let top = |i: usize| toks.get(i).filter(|t| t.depth == 0).and_then(upper_word);

    // The main verb: the first word, or after a WITH list the first top-level DML keyword.
    let mut verb_at = 0;
    if top(0).as_deref() == Some("WITH") {
        verb_at = (1..toks.len())
            .find(|&i| {
                matches!(
                    top(i).as_deref(),
                    Some("INSERT" | "UPDATE" | "DELETE" | "MERGE" | "SELECT")
                )
            })
            .unwrap_or(0);
    }
    let keyword = top(verb_at).unwrap_or_else(|| "UNKNOWN".to_string());
    let has_top_where = toks
        .iter()
        .skip(verb_at)
        .any(|t| t.depth == 0 && upper_word(t).as_deref() == Some("WHERE"));

    let mut verb = keyword.clone();
    let mut target = None;
    let mut destructive = None;
    let after = verb_at + 1;
    match keyword.as_str() {
        "UPDATE" => {
            target = read_name(
                toks,
                skip_words(toks, after, &["ONLY", "LOW_PRIORITY", "IGNORE"]),
            );
            if !has_top_where {
                destructive = Some(format!(
                    "UPDATE has no WHERE clause, so it changes every row in {}.",
                    target.as_deref().unwrap_or("the table")
                ));
            }
        }
        "DELETE" => {
            let i = skip_words(toks, after, &["LOW_PRIORITY", "QUICK", "IGNORE"]);
            target = if top(i).as_deref() == Some("FROM") {
                read_name(toks, skip_words(toks, i + 1, &["ONLY"]))
            } else {
                read_name(toks, i)
            };
            let name = target.as_deref().unwrap_or("the table");
            destructive = Some(if has_top_where {
                format!("This deletes rows from {name}.")
            } else {
                format!("DELETE has no WHERE clause, so it removes every row in {name}.")
            });
        }
        "INSERT" | "REPLACE" => {
            target = read_name(
                toks,
                skip_words(toks, after, &["LOW_PRIORITY", "DELAYED", "IGNORE", "INTO"]),
            );
        }
        "MERGE" => {
            target = read_name(toks, skip_words(toks, after, &["INTO"]));
        }
        "TRUNCATE" => {
            target = read_name(toks, skip_words(toks, after, &["TABLE", "ONLY"]));
            destructive = Some(format!(
                "TRUNCATE removes every row in {}.",
                target.as_deref().unwrap_or("the table")
            ));
        }
        "DROP" => {
            let mut i = after;
            let mut object = Vec::new();
            while let Some(w) = top(i) {
                if w == "MATERIALIZED" || DROP_OBJECTS.contains(&w.as_str()) {
                    object.push(w);
                    i += 1;
                } else {
                    break;
                }
            }
            i = skip_words(toks, i, &["CONCURRENTLY", "IF", "EXISTS"]);
            target = read_name(toks, i);
            let object = if object.is_empty() {
                "OBJECT".to_string()
            } else {
                object.join(" ")
            };
            verb = format!("DROP {object}");
            destructive = Some(format!(
                "DROP {object} removes {} and everything in it.",
                target.as_deref().unwrap_or("the object")
            ));
        }
        "ALTER" => {
            let object = top(after).unwrap_or_default();
            let i = skip_words(toks, after + 1, &["IF", "EXISTS", "ONLY"]);
            target = read_name(toks, i);
            verb = format!("ALTER {object}").trim().to_string();
            let drops = toks
                .iter()
                .skip(i)
                .any(|t| t.depth == 0 && upper_word(t).as_deref() == Some("DROP"));
            if drops {
                destructive = Some(format!(
                    "ALTER … DROP removes part of {} (for example a column and its data).",
                    target.as_deref().unwrap_or("the table")
                ));
            }
        }
        "CREATE" => {
            let mut i = skip_words(
                toks,
                after,
                &[
                    "OR",
                    "REPLACE",
                    "TEMP",
                    "TEMPORARY",
                    "UNLOGGED",
                    "UNIQUE",
                    "MATERIALIZED",
                ],
            );
            let object = top(i).unwrap_or_default();
            verb = format!("CREATE {object}").trim().to_string();
            i = skip_words(toks, i + 1, &["CONCURRENTLY", "IF", "NOT", "EXISTS"]);
            target = read_name(toks, i);
        }
        _ => {}
    }

    // A destructive statement hidden in a data-modifying CTE still needs confirmation.
    if destructive.is_none()
        && verb_at > 0
        && toks.iter().take(verb_at).any(|t| {
            matches!(
                upper_word(t).as_deref(),
                Some("DELETE" | "TRUNCATE" | "DROP")
            )
        })
    {
        destructive = Some("A WITH clause in this statement deletes data.".to_string());
    }

    WriteFacts {
        verb,
        target,
        statements: count,
        destructive,
    }
}

/// `EXPLAIN (FORMAT JSON) <statement>` for a single PostgreSQL UPDATE, DELETE, INSERT, or
/// MERGE. Plain `EXPLAIN` (without ANALYZE) only plans the statement; it never executes it.
/// `None` for every other engine or statement, which the UI shows as "Not estimated".
pub fn explain_estimate_sql(engine: EngineKind, sql: &str) -> Option<String> {
    if engine != EngineKind::Postgres {
        return None;
    }
    let statements = lex_statements(sql);
    let [only] = statements.as_slice() else {
        return None;
    };
    if !describe_write(sql).estimable() {
        return None;
    }
    let text = sql.get(only.start..only.end)?.trim();
    if text.is_empty() {
        return None;
    }
    Some(format!("EXPLAIN (FORMAT JSON) {text}"))
}

/// Estimated rows the write touches, from PostgreSQL `EXPLAIN (FORMAT JSON)` output. For a
/// `ModifyTable` root (which reports 0 rows without RETURNING), the estimate of its input plan
/// is used.
pub fn plan_rows_from_explain_json(value: &Value) -> Option<u64> {
    let plan = match value {
        Value::Array(items) => items.first()?.get("Plan")?,
        Value::Object(map) => map.get("Plan")?,
        Value::String(text) => {
            let parsed: Value = serde_json::from_str(text).ok()?;
            return plan_rows_from_explain_json(&parsed);
        }
        _ => return None,
    };
    let node = if plan.get("Node Type").and_then(Value::as_str) == Some("ModifyTable") {
        plan.get("Plans")?.as_array()?.first()?
    } else {
        plan
    };
    let rows = node.get("Plan Rows")?.as_f64()?;
    (rows.is_finite() && rows >= 0.0).then(|| rows.round() as u64)
}

/// [`plan_rows_from_explain_json`] for the first cell of an `EXPLAIN (FORMAT JSON)` result,
/// whether the driver decoded it as JSON or as text.
pub fn plan_rows_from_explain_cell(cell: &TypedValue) -> Option<u64> {
    match cell {
        TypedValue::Json(v) => plan_rows_from_explain_json(v),
        TypedValue::Text(t) => plan_rows_from_explain_json(&serde_json::from_str(t).ok()?),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_updates_and_where_clauses() {
        let f = describe_write(
            "UPDATE orders o\nSET customer_id = d.keep_id\nFROM customer_dupes d\nWHERE o.customer_id = ANY (d.duplicate_ids);",
        );
        assert_eq!(f.verb, "UPDATE");
        assert_eq!(f.target.as_deref(), Some("orders"));
        assert_eq!(f.kind_label(), "Write · UPDATE");
        assert!(f.destructive.is_none(), "newline before WHERE still counts");
        assert_eq!(f.action_label(), "Run change");
        assert!(f.confirm_word().is_none());
        assert!(f.estimable());

        let all = describe_write("update public.\"Orders\" set flag = (select 1 where true)");
        assert_eq!(all.target.as_deref(), Some("public.Orders"));
        assert_eq!(all.target_table(), Some("Orders"));
        assert!(
            all.destructive.is_some(),
            "a WHERE inside a sub-query is not a top-level WHERE"
        );
        assert_eq!(all.action_label(), "Update every row");
        assert_eq!(all.confirm_word().as_deref(), Some("Orders"));
    }

    #[test]
    fn every_delete_is_destructive() {
        let f = describe_write(
            "DELETE FROM customers c\nUSING customer_dupes d\nWHERE c.id = ANY (d.duplicate_ids);",
        );
        assert_eq!(f.verb, "DELETE");
        assert_eq!(f.target.as_deref(), Some("customers"));
        assert_eq!(
            f.destructive.as_deref(),
            Some("This deletes rows from customers.")
        );
        assert_eq!(f.confirm_word().as_deref(), Some("customers"));
        assert_eq!(f.action_label(), "Delete rows");

        let all = describe_write("-- clean up\ndelete from only audit.events");
        assert_eq!(all.target.as_deref(), Some("audit.events"));
        assert!(all.destructive.unwrap().contains("every row"));
    }

    #[test]
    fn drops_truncates_and_alters() {
        let d = describe_write("DROP TABLE IF EXISTS public.tmp_import CASCADE");
        assert_eq!(d.verb, "DROP TABLE");
        assert_eq!(d.target.as_deref(), Some("public.tmp_import"));
        assert_eq!(d.action_label(), "Drop table");
        assert_eq!(d.confirm_word().as_deref(), Some("tmp_import"));
        assert!(!d.estimable());

        let m = describe_write("drop materialized view reporting.daily");
        assert_eq!(m.verb, "DROP MATERIALIZED VIEW");
        assert_eq!(m.action_label(), "Drop materialized view");

        let t = describe_write("TRUNCATE TABLE sessions");
        assert_eq!(t.target.as_deref(), Some("sessions"));
        assert_eq!(t.action_label(), "Empty table");

        let a = describe_write("ALTER TABLE users DROP COLUMN legacy_flag");
        assert_eq!(a.verb, "ALTER TABLE");
        assert!(a.destructive.is_some());
        let add = describe_write("ALTER TABLE users ADD COLUMN nickname text");
        assert!(add.destructive.is_none());
    }

    #[test]
    fn creates_inserts_and_ctes() {
        let c = describe_write("CREATE VIEW reporting.revenue_by_region_30d AS\nSELECT 1");
        assert_eq!(c.verb, "CREATE VIEW");
        assert_eq!(c.target.as_deref(), Some("reporting.revenue_by_region_30d"));
        assert!(c.destructive.is_none());

        let i = describe_write("INSERT INTO audit_log (msg) VALUES ('drop; delete')");
        assert_eq!(i.verb, "INSERT");
        assert_eq!(i.target.as_deref(), Some("audit_log"));
        assert_eq!(i.statements, 1, "semicolons in literals do not split");
        assert!(i.destructive.is_none(), "keywords in literals are ignored");

        let w = describe_write(
            "WITH gone AS (DELETE FROM carts WHERE stale RETURNING id) SELECT count(*) FROM gone",
        );
        assert!(w.destructive.is_some());

        let u =
            describe_write("WITH d AS (SELECT 1) UPDATE t SET x = 1 WHERE id IN (SELECT * FROM d)");
        assert_eq!(u.verb, "UPDATE");
        assert_eq!(u.target.as_deref(), Some("t"));
        assert!(u.destructive.is_none());
    }

    #[test]
    fn multi_statement_steps_are_counted() {
        let f = describe_write("UPDATE a SET x = 1 WHERE id = 1; DELETE FROM b WHERE id = 2;");
        assert_eq!(f.statements, 2);
        assert_eq!(f.kind_label(), "Write · 2 statements");
        assert!(!f.estimable());
    }

    #[test]
    fn confirmation_is_exact_apart_from_case_and_spaces() {
        assert!(confirmation_matches(" Customers ", "customers"));
        assert!(!confirmation_matches("custo", "customers"));
        assert!(!confirmation_matches("", "customers"));
    }

    #[test]
    fn estimates_only_single_postgres_dml() {
        assert_eq!(
            explain_estimate_sql(
                EngineKind::Postgres,
                "  UPDATE orders SET x = 1 WHERE id = 3; -- trailing note\n"
            )
            .as_deref(),
            Some("EXPLAIN (FORMAT JSON) UPDATE orders SET x = 1 WHERE id = 3")
        );
        assert!(explain_estimate_sql(EngineKind::Mysql, "DELETE FROM t WHERE id = 1").is_none());
        assert!(explain_estimate_sql(EngineKind::Sqlite, "DELETE FROM t WHERE id = 1").is_none());
        assert!(explain_estimate_sql(EngineKind::Postgres, "DROP TABLE t").is_none());
        assert!(
            explain_estimate_sql(EngineKind::Postgres, "DELETE FROM t; DELETE FROM u").is_none(),
            "never EXPLAIN a multi-statement step"
        );
        assert!(explain_estimate_sql(EngineKind::Postgres, "SELECT 1").is_none());
    }

    #[test]
    fn reads_plan_rows_from_explain_json() {
        let modify: Value = serde_json::from_str(
            r#"[{"Plan": {"Node Type": "ModifyTable", "Operation": "Delete", "Plan Rows": 0,
                 "Plans": [{"Node Type": "Hash Join", "Plan Rows": 16}]}}]"#,
        )
        .unwrap();
        assert_eq!(plan_rows_from_explain_json(&modify), Some(16));

        let plain: Value =
            serde_json::from_str(r#"[{"Plan": {"Node Type": "Seq Scan", "Plan Rows": 23.4}}]"#)
                .unwrap();
        assert_eq!(plan_rows_from_explain_json(&plain), Some(23));

        let text =
            Value::String(r#"[{"Plan": {"Node Type": "Result", "Plan Rows": 1}}]"#.to_string());
        assert_eq!(plan_rows_from_explain_json(&text), Some(1));

        assert_eq!(plan_rows_from_explain_json(&Value::Null), None);
        assert_eq!(
            plan_rows_from_explain_cell(&TypedValue::Text(
                r#"[{"Plan": {"Node Type": "Seq Scan", "Plan Rows": 7}}]"#.to_string()
            )),
            Some(7)
        );
        assert_eq!(plan_rows_from_explain_cell(&TypedValue::Int(7)), None);
        assert_eq!(
            plan_rows_from_explain_json(
                &serde_json::json!([{"Plan": {"Node Type": "ModifyTable"}}])
            ),
            None
        );
    }
}
