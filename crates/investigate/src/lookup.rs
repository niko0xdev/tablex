//! Record lookup: from a value pasted out of a ticket (an ID, email, order number, or UUID)
//! to the key columns it could live in, and one bounded read per column.

use crate::sql::{self, Binds, TypeFamily};
use crate::{TableKey, TraceQuery};
use ds_db_core::qualify_table;
use ds_domain::{AppResult, EngineKind, TableMeta};

/// Longest value accepted as a lookup probe.
pub const MAX_PROBE_CHARS: usize = 256;

/// What the pasted value looks like, which decides the columns it can match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeValue {
    Integer(i64),
    Uuid(uuid::Uuid),
    Text(String),
}

impl ProbeValue {
    pub fn as_text(&self) -> String {
        match self {
            Self::Integer(i) => i.to_string(),
            Self::Uuid(u) => u.to_string(),
            Self::Text(s) => s.clone(),
        }
    }
}

/// Parses a pasted value: surrounding spaces and one pair of matching quotes are removed.
/// `None` for an empty value, one longer than [`MAX_PROBE_CHARS`], or one spanning lines.
pub fn parse_probe(input: &str) -> Option<ProbeValue> {
    let mut s = input.trim();
    for q in ['\'', '"', '`'] {
        if s.len() >= 2 && s.starts_with(q) && s.ends_with(q) {
            s = s[1..s.len() - 1].trim();
            break;
        }
    }
    if s.is_empty() || s.chars().count() > MAX_PROBE_CHARS || s.contains(['\n', '\r']) {
        return None;
    }
    if let Ok(i) = s.parse::<i64>() {
        return Some(ProbeValue::Integer(i));
    }
    if let Ok(u) = uuid::Uuid::parse_str(s) {
        return Some(ProbeValue::Uuid(u));
    }
    Some(ProbeValue::Text(s.to_string()))
}

/// Why a column is searched, strongest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CandidateReason {
    PrimaryKey,
    Unique,
    ForeignKey,
    Indexed,
    /// Not indexed, but its name suggests an identifier (`*_id`, email, code, number …).
    /// Never used on Production.
    Named,
}

impl CandidateReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::PrimaryKey => "Primary key",
            Self::Unique => "Unique",
            Self::ForeignKey => "Foreign key",
            Self::Indexed => "Indexed",
            Self::Named => "Not indexed",
        }
    }
}

/// One column a lookup reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupCandidate {
    pub table: TableKey,
    pub column: String,
    pub reason: CandidateReason,
    /// True when an index can serve the read.
    pub indexed: bool,
}

const IDENTIFIER_HINTS: &[&str] = &[
    "email", "uuid", "code", "ref", "number", "slug", "external", "username", "handle", "sku",
    "phone",
];

fn identifier_like(column: &str) -> bool {
    let c = column.to_ascii_lowercase();
    c == "id" || c.ends_with("_id") || IDENTIFIER_HINTS.iter().any(|h| c.contains(h))
}

/// True when `column` is the leading column of the primary key or of an index, so an
/// equality read on it can use that index.
pub(crate) fn leading_indexed(meta: &TableMeta, column: &str) -> bool {
    meta.primary_key_columns
        .first()
        .is_some_and(|c| c == column)
        || meta
            .indexes
            .iter()
            .any(|i| i.columns.first().is_some_and(|c| c == column))
        || meta.columns.iter().any(|c| c.name == column && c.is_unique)
}

fn compatible(probe: &ProbeValue, family: TypeFamily, column: &str) -> bool {
    match (probe, family) {
        (ProbeValue::Integer(_), TypeFamily::Integer) => true,
        // An order number such as 1042 may be stored as text.
        (ProbeValue::Integer(_), f) if f.is_text() => identifier_like(column),
        (ProbeValue::Uuid(_), TypeFamily::Uuid) => true,
        (ProbeValue::Uuid(_) | ProbeValue::Text(_), f) => f.is_text(),
        _ => false,
    }
}

/// The columns a lookup reads, and how many could hold the value before the limit applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateSearch {
    /// Strongest reason first, at most the limit.
    pub candidates: Vec<LookupCandidate>,
    /// Every column that could hold the value. More than `candidates.len()` when the limit
    /// cut the list, so the search is partial.
    pub total: usize,
}

/// The columns `probe` could live in, strongest reason first, at most `limit`, with the
/// number there were before the limit.
///
/// On Production only columns an index can serve are searched. Elsewhere, foreign key
/// columns and identifier-like names are searched too.
pub fn lookup_candidates(
    tables: &[TableMeta],
    probe: &ProbeValue,
    production: bool,
    limit: usize,
) -> CandidateSearch {
    let mut out = Vec::new();
    for meta in tables {
        let key = TableKey::of(meta);
        for col in &meta.columns {
            let family = sql::family(&col.data_type);
            if !compatible(probe, family, &col.name) {
                continue;
            }
            let indexed = leading_indexed(meta, &col.name);
            let in_fk = meta
                .foreign_keys
                .iter()
                .any(|fk| fk.columns.first() == Some(&col.name));
            let reason = if meta.primary_key_columns.first() == Some(&col.name) {
                CandidateReason::PrimaryKey
            } else if col.is_unique
                || meta
                    .indexes
                    .iter()
                    .any(|i| i.is_unique && i.columns.first() == Some(&col.name))
            {
                CandidateReason::Unique
            } else if in_fk {
                CandidateReason::ForeignKey
            } else if indexed {
                CandidateReason::Indexed
            } else if identifier_like(&col.name) {
                CandidateReason::Named
            } else {
                continue;
            };
            // Text probes only search text columns that look like identifiers or are keys,
            // so free text such as a status word does not read every text column.
            if matches!(probe, ProbeValue::Text(_))
                && reason >= CandidateReason::Indexed
                && !identifier_like(&col.name)
            {
                continue;
            }
            if production && !indexed {
                continue;
            }
            out.push(LookupCandidate {
                table: key.clone(),
                column: col.name.clone(),
                reason,
                indexed,
            });
        }
    }
    let email = matches!(probe, ProbeValue::Text(s) if s.contains('@'));
    out.sort_by(|a, b| {
        let a_mail = email && a.column.to_ascii_lowercase().contains("email");
        let b_mail = email && b.column.to_ascii_lowercase().contains("email");
        b_mail
            .cmp(&a_mail)
            .then(a.reason.cmp(&b.reason))
            .then(a.table.cmp(&b.table))
            .then(a.column.cmp(&b.column))
    });
    let total = out.len();
    out.truncate(limit);
    CandidateSearch {
        candidates: out,
        total,
    }
}

/// How much of the schema a lookup covered. A lookup that found nothing is only a real
/// empty result when the coverage is complete; otherwise the gaps say where the value may
/// still be.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LookupCoverage {
    /// Tables listed in the searched schemas.
    pub tables_listed: usize,
    /// Tables described, so their columns could be considered.
    pub tables_described: usize,
    /// The most tables a lookup describes.
    pub table_limit: usize,
    /// Tables listed but not described because of [`Self::table_limit`].
    pub tables_over_limit: usize,
    /// Tables that could not be described, with the reason.
    pub tables_failed: Vec<(TableKey, String)>,
    /// Schemas whose tables could not be listed, with the reason.
    pub namespaces_failed: Vec<(String, String)>,
    /// Columns that could hold the value.
    pub candidate_columns: usize,
    /// Columns read: at most the column limit.
    pub columns_searched: usize,
    /// Reads that failed, timed out, or were cancelled.
    pub reads_failed: usize,
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl LookupCoverage {
    /// True when every column that could hold the value was read successfully.
    pub fn is_complete(&self) -> bool {
        self.gaps().is_empty()
    }

    /// `Searched 40 of 132 candidate columns in 200 of 250 tables`.
    pub fn summary(&self) -> String {
        let columns = if self.columns_searched == self.candidate_columns {
            count(
                self.columns_searched,
                "candidate column",
                "candidate columns",
            )
        } else {
            format!(
                "{} of {} candidate columns",
                self.columns_searched, self.candidate_columns
            )
        };
        let tables = if self.tables_described == self.tables_listed {
            count(self.tables_described, "table", "tables")
        } else {
            format!("{} of {} tables", self.tables_described, self.tables_listed)
        };
        format!("Searched {columns} in {tables}")
    }

    /// One sentence per way the search was partial. Empty when it was complete.
    pub fn gaps(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.columns_searched < self.candidate_columns {
            out.push(format!(
                "{} not read because of the {}-column limit",
                count(
                    self.candidate_columns - self.columns_searched,
                    "candidate column was",
                    "candidate columns were"
                ),
                self.columns_searched
            ));
        }
        if self.tables_over_limit > 0 {
            out.push(format!(
                "{} not searched because of the {}-table limit",
                count(self.tables_over_limit, "table was", "tables were"),
                self.table_limit
            ));
        }
        if !self.tables_failed.is_empty() {
            let names: Vec<String> = self
                .tables_failed
                .iter()
                .take(3)
                .map(|(t, _)| t.display())
                .collect();
            let more = self.tables_failed.len().saturating_sub(names.len());
            out.push(format!(
                "{} not be described ({}{})",
                count(self.tables_failed.len(), "table could", "tables could"),
                names.join(", "),
                if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                }
            ));
        }
        for (ns, reason) in &self.namespaces_failed {
            out.push(format!("Schema {ns} could not be listed: {reason}"));
        }
        if self.reads_failed > 0 {
            out.push(count(
                self.reads_failed,
                "read failed or was cancelled",
                "reads failed or were cancelled",
            ));
        }
        out
    }
}

/// `SELECT * FROM <table> WHERE <column> = <probe> LIMIT <row_limit + 1>`.
pub fn lookup_query(
    engine: EngineKind,
    tables: &[TableMeta],
    candidate: &LookupCandidate,
    probe: &ProbeValue,
    row_limit: usize,
) -> AppResult<TraceQuery> {
    let family = crate::find_table(tables, &candidate.table)
        .and_then(|m| m.columns.iter().find(|c| c.name == candidate.column))
        .map(|c| sql::family(&c.data_type))
        .unwrap_or(TypeFamily::Other);
    let mut binds = Binds::default();
    let cond = sql::equals(
        engine,
        &candidate.column,
        family,
        &probe.as_text(),
        !candidate.indexed,
        &mut binds,
    )?;
    let table = qualify_table(engine, &candidate.table.namespace, &candidate.table.name)?;
    Ok(TraceQuery {
        sql: format!("SELECT * FROM {table} WHERE {cond} LIMIT {}", row_limit + 1),
        params: binds.params,
        param_columns: binds.columns,
        row_limit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::shop;
    use ds_domain::TypedValue;

    fn cols(c: &[LookupCandidate]) -> Vec<String> {
        c.iter()
            .map(|c| format!("{}.{}", c.table.name, c.column))
            .collect()
    }

    #[test]
    fn probes_are_trimmed_unquoted_and_typed() {
        assert_eq!(parse_probe("  1042 "), Some(ProbeValue::Integer(1042)));
        assert_eq!(parse_probe("'1042'"), Some(ProbeValue::Integer(1042)));
        assert!(matches!(
            parse_probe("6f1c2a0e-9d8b-4c1e-8f6a-2b3c4d5e6f70"),
            Some(ProbeValue::Uuid(_))
        ));
        assert_eq!(
            parse_probe("\"ana@example.com\""),
            Some(ProbeValue::Text("ana@example.com".to_string()))
        );
        assert_eq!(parse_probe("   "), None);
        assert_eq!(parse_probe("a\nb"), None);
        assert_eq!(parse_probe(&"x".repeat(MAX_PROBE_CHARS + 1)), None);
    }

    #[test]
    fn integer_probe_searches_keys_and_identifier_like_text() {
        let tables = shop();
        let found = lookup_candidates(&tables, &ProbeValue::Integer(7), false, 40).candidates;
        let names = cols(&found);
        assert_eq!(found[0].reason, CandidateReason::PrimaryKey);
        assert!(names.contains(&"orders.customer_id".to_string()));
        assert!(names.contains(&"orders.number".to_string()));
        assert!(names.contains(&"payments.order_id".to_string()));
        // Status is text but not identifier-like.
        assert!(!names.contains(&"orders.status".to_string()));
    }

    #[test]
    fn production_only_searches_indexed_columns() {
        let tables = shop();
        let found = lookup_candidates(&tables, &ProbeValue::Integer(7), true, 40).candidates;
        assert!(found.iter().all(|c| c.indexed));
        let names = cols(&found);
        assert!(names.contains(&"orders.customer_id".to_string()));
        // order_items.order_id has a foreign key but no index.
        assert!(!names.contains(&"order_items.order_id".to_string()));
        assert!(!names.contains(&"payments.order_id".to_string()));
    }

    #[test]
    fn email_columns_come_first_for_an_email() {
        let tables = shop();
        let probe = parse_probe("ana@example.com").unwrap();
        let found = lookup_candidates(&tables, &probe, false, 40).candidates;
        assert_eq!(cols(&found)[0], "customers.email");
        // Never a password column.
        assert!(!cols(&found).iter().any(|c| c.contains("password")));
    }

    #[test]
    fn the_column_limit_is_reported_not_hidden() {
        let tables = shop();
        let all = lookup_candidates(&tables, &ProbeValue::Integer(7), false, 40);
        let cut = lookup_candidates(&tables, &ProbeValue::Integer(7), false, 2);
        assert_eq!(cut.candidates.len(), 2);
        assert_eq!(cut.total, all.total);
        assert!(cut.total > 2);
    }

    #[test]
    fn partial_coverage_is_spelled_out() {
        let complete = LookupCoverage {
            tables_listed: 4,
            tables_described: 4,
            table_limit: 200,
            candidate_columns: 6,
            columns_searched: 6,
            ..LookupCoverage::default()
        };
        assert!(complete.is_complete());
        assert_eq!(
            complete.summary(),
            "Searched 6 candidate columns in 4 tables"
        );

        let partial = LookupCoverage {
            tables_listed: 250,
            tables_described: 197,
            table_limit: 200,
            tables_over_limit: 50,
            tables_failed: vec![
                (TableKey::new("public", "a"), "permission denied".into()),
                (TableKey::new("public", "b"), "permission denied".into()),
                (TableKey::new("public", "c"), "timeout".into()),
                (TableKey::new("public", "d"), "timeout".into()),
            ],
            namespaces_failed: vec![("audit".into(), "permission denied".into())],
            candidate_columns: 132,
            columns_searched: 40,
            reads_failed: 1,
        };
        assert!(!partial.is_complete());
        assert_eq!(
            partial.summary(),
            "Searched 40 of 132 candidate columns in 197 of 250 tables"
        );
        assert_eq!(
            partial.gaps(),
            vec![
                "92 candidate columns were not read because of the 40-column limit",
                "50 tables were not searched because of the 200-table limit",
                "4 tables could not be described (public.a, public.b, public.c and 1 more)",
                "Schema audit could not be listed: permission denied",
                "1 read failed or was cancelled",
            ]
        );
    }

    #[test]
    fn fixed_char_keys_are_candidates_and_cast_the_parameter() {
        let mut tables = shop();
        tables[0]
            .columns
            .push(crate::fixtures::col("code", "character"));
        crate::fixtures::index(&mut tables[0], &["code"], true);
        let probe = parse_probe("AB12").unwrap();
        let found = lookup_candidates(&tables, &probe, true, 40).candidates;
        let cand = found.iter().find(|c| c.column == "code").unwrap();
        let q = lookup_query(EngineKind::Postgres, &tables, cand, &probe, 20).unwrap();
        assert_eq!(
            q.sql,
            "SELECT * FROM \"public\".\"customers\" WHERE \"code\" = $1::text::bpchar LIMIT 21"
        );
    }

    #[test]
    fn lookup_sql_is_parameterised_and_bounded() {
        let tables = shop();
        let probe = ProbeValue::Integer(7);
        let cand = &lookup_candidates(&tables, &probe, true, 40).candidates[0];
        let q = lookup_query(EngineKind::Postgres, &tables, cand, &probe, 20).unwrap();
        assert_eq!(
            q.sql,
            "SELECT * FROM \"public\".\"customers\" WHERE \"id\" = $1::text::bigint LIMIT 21"
        );
        assert_eq!(q.params, vec![TypedValue::Text("7".to_string())]);
        assert_eq!(q.row_limit, 20);
    }

    #[test]
    fn a_hostile_probe_stays_a_parameter() {
        let tables = shop();
        let probe = parse_probe("x' OR 1=1 --").unwrap();
        let cand = LookupCandidate {
            table: TableKey::new("public", "customers"),
            column: "email".to_string(),
            reason: CandidateReason::Unique,
            indexed: true,
        };
        let q = lookup_query(EngineKind::Mysql, &tables, &cand, &probe, 5).unwrap();
        assert_eq!(
            q.sql,
            "SELECT * FROM `public`.`customers` WHERE `email` = ? LIMIT 6"
        );
        assert_eq!(q.params, vec![TypedValue::Text("x' OR 1=1 --".to_string())]);
    }
}
