//! Timeline: the timestamps of every row in a trace, oldest first, so a developer can read
//! what happened in order (created, paid, shipped, deleted …).

use crate::trace::Trace;
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use ds_domain::TypedValue;

/// One timestamp from one row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineEvent {
    /// The moment, in UTC when the value carried a time zone, else as stored.
    pub at: NaiveDateTime,
    /// False when the stored value had no time zone, so `at` is the database's local time.
    pub zoned: bool,
    pub node: usize,
    pub table: String,
    pub row_label: String,
    pub column: String,
}

impl TimelineEvent {
    /// `29/11/2026 14:05:09 UTC`, or without `UTC` when the value had no time zone.
    pub fn display_time(&self) -> String {
        let s = self.at.format("%d/%m/%Y %H:%M:%S").to_string();
        if self.zoned { format!("{s} UTC") } else { s }
    }
}

const TIME_SUFFIXES: &[&str] = &["_at", "_on", "_time", "_date", "_ts"];
const TIME_NAMES: &[&str] = &["created", "updated", "deleted", "timestamp", "date", "time"];

fn time_like(column: &str) -> bool {
    let c = column.to_ascii_lowercase();
    TIME_SUFFIXES.iter().any(|s| c.ends_with(s)) || TIME_NAMES.contains(&c.as_str())
}

/// Parses RFC 3339 (`2026-11-29T14:05:09+07:00`), `YYYY-MM-DD HH:MM:SS[.f]`, the same with
/// `T`, and plain dates. Returns the moment and whether it carried a time zone.
pub(crate) fn parse_moment(text: &str) -> Option<(NaiveDateTime, bool)> {
    let s = text.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some((dt.with_timezone(&Utc).naive_utc(), true));
    }
    for fmt in ["%Y-%m-%d %H:%M:%S%.f%#z", "%Y-%m-%d %H:%M:%S%#z"] {
        if let Ok(dt) = DateTime::parse_from_str(s, fmt) {
            return Some((dt.with_timezone(&Utc).naive_utc(), true));
        }
    }
    for fmt in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f"] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some((dt, false));
        }
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|dt| (dt, false))
}

/// Every timestamp in the trace, oldest first. Columns count when their value is a date or
/// timestamp, or when their name looks like one (`*_at`, `created`, …) and parses as one.
pub fn timeline(trace: &Trace) -> Vec<TimelineEvent> {
    let mut out = Vec::new();
    for node in &trace.nodes {
        for (column, value) in node.row.columns.iter().zip(&node.row.values) {
            let text = match value {
                TypedValue::Timestamp(s) | TypedValue::Date(s) => s,
                TypedValue::Text(s) if time_like(column) => s,
                _ => continue,
            };
            let Some((at, zoned)) = parse_moment(text) else {
                continue;
            };
            out.push(TimelineEvent {
                at,
                zoned,
                node: node.id,
                table: node.row.table.name.clone(),
                row_label: node.row.key_label(),
                column: column.clone(),
            });
        }
    }
    out.sort_by(|a, b| {
        a.at.cmp(&b.at)
            .then(a.node.cmp(&b.node))
            .then(a.column.cmp(&b.column))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::shop;
    use crate::relations::relations;
    use crate::trace::{PlanContext, TraceRow};
    use crate::{Limits, TableKey};
    use ds_domain::{EngineKind, Environment};

    #[test]
    fn parses_common_forms() {
        let (at, zoned) = parse_moment("2026-11-29T14:05:09+07:00").unwrap();
        assert!(zoned);
        assert_eq!(at.to_string(), "2026-11-29 07:05:09");
        assert!(parse_moment("2026-11-29 14:05:09.123").is_some_and(|(_, z)| !z));
        assert!(parse_moment("2026-11-29 14:05:09+00").is_some_and(|(_, z)| z));
        assert!(parse_moment("2026-11-29").is_some());
        assert!(parse_moment("yesterday").is_none());
    }

    #[test]
    fn orders_events_across_rows() {
        let tables = shop();
        let rels = relations(&tables);
        let ctx = PlanContext {
            tables: &tables,
            relations: &rels,
            engine: EngineKind::Postgres,
            production: false,
            limits: Limits::for_environment(Environment::Dev, 30),
        };
        let root = TraceRow::new(
            TableKey::new("public", "orders"),
            vec![
                "id".into(),
                "customer_id".into(),
                "created_at".into(),
                "status".into(),
            ],
            vec![
                TypedValue::Int(1),
                TypedValue::Int(7),
                TypedValue::Timestamp("2026-11-29T10:00:00+00:00".into()),
                TypedValue::Text("paid".into()),
            ],
            &tables,
        );
        let mut trace = crate::Trace::new(root, &ctx);
        assert!(trace.start_edge(0, 0).is_some());
        let customer = TraceRow::new(
            TableKey::new("public", "customers"),
            vec!["id".into(), "created_at".into()],
            vec![
                TypedValue::Int(7),
                TypedValue::Text("2026-01-02 08:00:00".into()),
            ],
            &tables,
        );
        trace.finish_edge(0, 0, vec![customer], &ctx);
        let events = timeline(&trace);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].table, "customers");
        assert_eq!(events[0].display_time(), "02/01/2026 08:00:00");
        assert_eq!(events[1].display_time(), "29/11/2026 10:00:00 UTC");
    }
}
