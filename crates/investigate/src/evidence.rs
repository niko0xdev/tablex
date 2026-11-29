//! Evidence: a trace rendered as Markdown for a ticket. Secret-like columns (passwords,
//! tokens, keys) are always redacted, long values are cut, and binary values are shown only
//! by size.

use crate::lookup::LookupCoverage;
use crate::timeline::TimelineEvent;
use crate::trace::Trace;
use chrono::{DateTime, Utc};
use ds_domain::TypedValue;

/// Columns shown per row before the rest are summarised.
pub const MAX_EVIDENCE_COLUMNS: usize = 40;
/// Characters kept per value.
pub const MAX_EVIDENCE_VALUE_CHARS: usize = 160;
pub(crate) const REDACTED: &str = "[redacted]";

const SECRET_HINTS: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "token",
    "api_key",
    "apikey",
    "private_key",
    "credential",
];
/// Matched as whole name segments only (`otp_code`, `mfa`), so `footprint` stays visible.
const SECRET_SEGMENTS: &[&str] = &["salt", "otp", "mfa"];

/// True for columns whose values must never be copied out: passwords, hashes of them,
/// tokens, keys, salts, and one-time codes.
pub fn is_secret_column(column: &str) -> bool {
    let c = column.to_ascii_lowercase();
    SECRET_HINTS.iter().any(|h| c.contains(h))
        || c.split(|ch: char| !ch.is_ascii_alphanumeric())
            .any(|seg| SECRET_SEGMENTS.contains(&seg))
}

/// Where and when the evidence was captured.
#[derive(Debug, Clone)]
pub struct EvidenceContext {
    pub connection: String,
    pub engine: String,
    pub environment: String,
    pub readonly: bool,
    pub captured_at: DateTime<Utc>,
    /// The value the developer searched for, when the trace started from a lookup.
    pub probe: Option<String>,
    /// How much of the schema that lookup covered, so a partial search is never read as
    /// a complete one.
    pub lookup: Option<LookupCoverage>,
}

/// One table cell: pipes escaped and line breaks flattened so the table stays intact.
fn cell(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace(['\r', '\n'], " ")
}

fn value_text(column: &str, value: &TypedValue) -> String {
    if is_secret_column(column) && !value.is_null() {
        return REDACTED.to_string();
    }
    match value {
        TypedValue::Null => "NULL".to_string(),
        other => cell(&other.display_truncated(MAX_EVIDENCE_VALUE_CHARS)),
    }
}

/// The trace as Markdown: context, rows in reading order with how each was reached, the
/// timeline, and every read with its SQL and parameters.
pub fn evidence_markdown(ctx: &EvidenceContext, trace: &Trace, events: &[TimelineEvent]) -> String {
    let mut md = String::new();
    let title = trace
        .root()
        .map(|r| format!("{} · {}", r.row.table.display(), r.row.key_label()))
        .unwrap_or_else(|| "empty trace".to_string());
    md.push_str(&format!("# Record trace: {title}\n\n"));
    md.push_str(&format!(
        "- Connection: {} ({}, {}{})\n",
        ctx.connection,
        ctx.environment,
        ctx.engine,
        if ctx.readonly { ", read-only" } else { "" }
    ));
    md.push_str(&format!(
        "- Captured: {}\n",
        ctx.captured_at.format("%d/%m/%Y %H:%M UTC")
    ));
    if let Some(p) = &ctx.probe {
        md.push_str(&format!("- Searched for: `{}`\n", p.replace('`', "'")));
    }
    if let Some(cov) = &ctx.lookup {
        md.push_str(&format!("- Lookup: {}\n", cov.summary()));
        let gaps = cov.gaps();
        if gaps.is_empty() {
            md.push_str("- Lookup coverage: complete\n");
        } else {
            md.push_str("- Lookup coverage: partial, so other rows may hold the value\n");
            for gap in gaps {
                md.push_str(&format!("  - {gap}\n"));
            }
        }
    }
    md.push_str(&format!(
        "- Rows: {}; reads: {}\n",
        trace.nodes.len(),
        trace.log.len()
    ));

    md.push_str("\n## Rows\n");
    for (n, (id, _)) in trace.order().into_iter().enumerate() {
        let node = &trace.nodes[id];
        md.push_str(&format!(
            "\n### {}. {} · {}\n\n",
            n + 1,
            node.row.table.display(),
            node.row.key_label()
        ));
        match &node.via {
            Some((from, label)) => md.push_str(&format!(
                "Reached from row {} through {}.\n\n",
                trace
                    .order()
                    .iter()
                    .position(|(i, _)| i == from)
                    .map_or(0, |p| p + 1),
                label
            )),
            None => md.push_str("Starting row.\n\n"),
        }
        md.push_str("| Column | Value |\n| --- | --- |\n");
        for (column, value) in node
            .row
            .columns
            .iter()
            .zip(&node.row.values)
            .take(MAX_EVIDENCE_COLUMNS)
        {
            md.push_str(&format!(
                "| {} | {} |\n",
                cell(column),
                value_text(column, value)
            ));
        }
        if node.row.columns.len() > MAX_EVIDENCE_COLUMNS {
            md.push_str(&format!(
                "\n{} more columns not shown.\n",
                node.row.columns.len() - MAX_EVIDENCE_COLUMNS
            ));
        }
    }

    if !events.is_empty() {
        md.push_str("\n## Timeline\n\n| Time | Row | Column |\n| --- | --- | --- |\n");
        for e in events {
            md.push_str(&format!(
                "| {} | {} · {} | {} |\n",
                e.display_time(),
                cell(&e.table),
                cell(&e.row_label),
                cell(&e.column)
            ));
        }
        if events.iter().any(|e| !e.zoned) {
            md.push_str("\nTimes without UTC were stored without a time zone.\n");
        }
    }

    if !trace.log.is_empty() {
        md.push_str("\n## Reads\n");
        for q in &trace.log {
            let outcome = match &q.error {
                Some(e) => format!("failed: {e}"),
                None => format!(
                    "{} {}, {} ms",
                    q.rows,
                    if q.rows == 1 { "row" } else { "rows" },
                    q.elapsed_ms
                ),
            };
            md.push_str(&format!(
                "\n{} ({outcome})\n\n```sql\n{}\n```\n",
                q.label, q.sql
            ));
        }
    }
    md
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::shop;
    use crate::relations::relations;
    use crate::trace::{PlanContext, QueryLogEntry, TraceRow};
    use crate::{Limits, TableKey, timeline};
    use chrono::TimeZone;
    use ds_domain::{EngineKind, Environment};

    #[test]
    fn secrets_are_recognised() {
        assert!(is_secret_column("password_hash"));
        assert!(is_secret_column("API_KEY"));
        assert!(is_secret_column("reset_token"));
        assert!(!is_secret_column("email"));
        assert!(!is_secret_column("customer_id"));
        assert!(is_secret_column("otp_code"));
        assert!(!is_secret_column("footprint"));
    }

    #[test]
    fn markdown_redacts_secrets_and_keeps_tables_intact() {
        let tables = shop();
        let rels = relations(&tables);
        let ctx = PlanContext {
            tables: &tables,
            relations: &rels,
            engine: EngineKind::Postgres,
            production: true,
            limits: Limits::for_environment(Environment::Production, 30),
        };
        let root = TraceRow::new(
            TableKey::new("public", "customers"),
            vec![
                "id".into(),
                "email".into(),
                "password_hash".into(),
                "note".into(),
            ],
            vec![
                TypedValue::Int(7),
                TypedValue::Text("ana@example.com".into()),
                TypedValue::Text("$argon2id$v=19$abc".into()),
                TypedValue::Text("a|b\nc".into()),
            ],
            &tables,
        );
        let mut trace = Trace::new(root, &ctx);
        trace.record(QueryLogEntry {
            label: "Lookup customers.email".into(),
            sql: "SELECT * FROM \"public\".\"customers\" WHERE \"email\" = $1::text LIMIT 21\n-- $1 = 'ana@example.com'".into(),
            rows: 1,
            elapsed_ms: 4,
            error: None,
        });
        let ev = EvidenceContext {
            connection: "Shop".into(),
            engine: "PostgreSQL".into(),
            environment: "Production".into(),
            readonly: true,
            captured_at: Utc.with_ymd_and_hms(2026, 11, 29, 14, 5, 0).unwrap(),
            probe: Some("ana@example.com".into()),
            lookup: Some(LookupCoverage {
                tables_listed: 250,
                tables_described: 200,
                table_limit: 200,
                tables_over_limit: 50,
                candidate_columns: 132,
                columns_searched: 40,
                ..LookupCoverage::default()
            }),
        };
        let md = evidence_markdown(&ev, &trace, &timeline(&trace));
        assert!(md.starts_with("# Record trace: public.customers · id 7\n"));
        assert!(md.contains("- Connection: Shop (Production, PostgreSQL, read-only)"));
        assert!(md.contains("- Captured: 29/11/2026 14:05 UTC"));
        assert!(md.contains("| password_hash | [redacted] |"));
        assert!(!md.contains("argon2"));
        assert!(md.contains("| note | a\\|b c |"));
        assert!(md.contains("Lookup customers.email (1 row, 4 ms)"));
        assert!(md.contains("- Lookup: Searched 40 of 132 candidate columns in 200 of 250 tables"));
        assert!(md.contains("- Lookup coverage: partial, so other rows may hold the value"));
        assert!(md.contains("  - 50 tables were not searched because of the 200-table limit"));
    }
}
