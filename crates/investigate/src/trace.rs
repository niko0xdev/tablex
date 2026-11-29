//! Record trace: a graph of rows reached from one starting row by following relations to
//! parent rows (this row's foreign keys) and child rows (rows whose foreign keys point here).
//!
//! Relations are planned when a row joins the trace and read only when the developer
//! expands them. Each read is bounded by [`Limits::edge_rows`]; a row already in the trace
//! is reused rather than added again, so cycles end.

use crate::evidence::{REDACTED, is_secret_column};
use crate::relations::{Relation, columns_indexed};
use crate::sql::{self, Binds, TypeFamily};
use crate::{Limits, TableKey, TraceQuery, find_table};
use ds_db_core::qualify_table;
use ds_domain::{EngineKind, TableMeta, TypedValue};

/// One row in the trace.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceRow {
    pub table: TableKey,
    pub columns: Vec<String>,
    pub values: Vec<TypedValue>,
    /// Columns that identify the row (primary key, else a non-null unique key). Empty when
    /// the table has none.
    pub key_columns: Vec<String>,
}

impl TraceRow {
    pub fn new(
        table: TableKey,
        columns: Vec<String>,
        values: Vec<TypedValue>,
        tables: &[TableMeta],
    ) -> Self {
        let key_columns = find_table(tables, &table)
            .and_then(TableMeta::stable_key_columns)
            .filter(|cols| cols.iter().all(|c| columns.contains(c)))
            .unwrap_or_default();
        Self {
            table,
            columns,
            values,
            key_columns,
        }
    }

    pub fn value(&self, column: &str) -> Option<&TypedValue> {
        self.columns
            .iter()
            .position(|c| c == column)
            .and_then(|i| self.values.get(i))
    }

    /// Identifies the row within its table: its key values, else every value. The values
    /// keep their type and are escaped (`Debug`), so composite keys such as `("a|b", "c")`
    /// and `("a", "b|c")`, or NULL and the text `NULL`, never collide.
    pub fn identity(&self) -> String {
        let cols: Vec<&String> = if self.key_columns.is_empty() {
            self.columns.iter().collect()
        } else {
            self.key_columns.iter().collect()
        };
        let parts: Vec<Option<&TypedValue>> = cols.iter().map(|c| self.value(c)).collect();
        format!(
            "{:?}",
            (&self.table.namespace, &self.table.name, cols, parts)
        )
    }

    /// `id 1042`, or the first column's value when the table has no key. Values of
    /// secret-like columns (a `token` primary key, say) are redacted as in the row tables.
    pub fn key_label(&self) -> String {
        let cols: Vec<&String> = if self.key_columns.is_empty() {
            self.columns.iter().take(1).collect()
        } else {
            self.key_columns.iter().collect()
        };
        cols.iter()
            .map(|c| {
                let shown = match self.value(c) {
                    Some(v) if is_secret_column(c) && !v.is_null() => REDACTED.to_string(),
                    Some(v) => v.display_truncated(40),
                    None => String::new(),
                };
                format!("{c} {shown}")
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// The row this one refers to.
    Parent,
    /// Rows that refer to this one.
    Child,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EdgeOutcome {
    Ready(TraceQuery),
    /// Not followed, with the reason shown to the developer.
    Skipped(String),
}

/// A relation that can be followed from one row.
#[derive(Debug, Clone, PartialEq)]
pub struct EdgePlan {
    pub relation: Relation,
    pub direction: Direction,
    pub outcome: EdgeOutcome,
}

impl EdgePlan {
    /// The table the relation leads to.
    pub fn target(&self) -> &TableKey {
        match self.direction {
            Direction::Parent => &self.relation.parent,
            Direction::Child => &self.relation.child,
        }
    }

    /// `customers via customer_id`.
    pub fn label(&self) -> String {
        format!(
            "{} via {}",
            self.target().name,
            self.relation.child_columns.join(", ")
        )
    }
}

/// Everything planning needs about the connection.
#[derive(Debug, Clone, Copy)]
pub struct PlanContext<'a> {
    pub tables: &'a [TableMeta],
    pub relations: &'a [Relation],
    pub engine: EngineKind,
    pub production: bool,
    pub limits: Limits,
}

fn column_family(tables: &[TableMeta], table: &TableKey, column: &str) -> Option<TypeFamily> {
    find_table(tables, table)?
        .columns
        .iter()
        .find(|c| c.name == column)
        .map(|c| sql::family(&c.data_type))
}

/// Builds the bounded read for one edge, or the reason it is not followed.
fn edge_query(
    row: &TraceRow,
    relation: &Relation,
    direction: Direction,
    ctx: &PlanContext<'_>,
) -> EdgeOutcome {
    let (from_cols, target, target_cols) = match direction {
        Direction::Parent => (
            &relation.child_columns,
            &relation.parent,
            &relation.parent_columns,
        ),
        Direction::Child => (
            &relation.parent_columns,
            &relation.child,
            &relation.child_columns,
        ),
    };
    let indexed = columns_indexed(ctx.tables, target, target_cols)
        || (direction == Direction::Parent
            && !relation.is_inferred()
            && find_table(ctx.tables, target).is_none());
    if ctx.production && !indexed {
        return EdgeOutcome::Skipped(format!(
            "No index on {}.{}, so it is not followed on Production",
            target.name,
            target_cols.join(", ")
        ));
    }

    let mut binds = Binds::default();
    let mut conds = Vec::new();
    for (from, to) in from_cols.iter().zip(target_cols) {
        let Some(value) = row.value(from) else {
            return EdgeOutcome::Skipped(format!("{from} is not in this row"));
        };
        if value.is_null() {
            return EdgeOutcome::Skipped(format!("{from} is empty"));
        }
        let Some(text) = sql::key_text(value) else {
            return EdgeOutcome::Skipped(format!("{from} cannot be matched by value"));
        };
        // Both sides of a relation share a type; fall back to the side that is described.
        let family = column_family(ctx.tables, target, to)
            .or_else(|| column_family(ctx.tables, &row.table, from))
            .unwrap_or(TypeFamily::Other);
        match sql::equals(ctx.engine, to, family, &text, !indexed, &mut binds) {
            Ok(c) => conds.push(c),
            Err(e) => return EdgeOutcome::Skipped(e.message),
        }
    }
    let table = match qualify_table(ctx.engine, &target.namespace, &target.name) {
        Ok(t) => t,
        Err(e) => return EdgeOutcome::Skipped(e.message),
    };
    EdgeOutcome::Ready(TraceQuery {
        sql: format!(
            "SELECT * FROM {table} WHERE {} LIMIT {}",
            conds.join(" AND "),
            ctx.limits.edge_rows + 1
        ),
        params: binds.params,
        param_columns: binds.columns,
        row_limit: ctx.limits.edge_rows,
    })
}

/// The relations `row` can follow: parents first, then children, each by table name.
pub fn plan_edges(row: &TraceRow, ctx: &PlanContext<'_>) -> Vec<EdgePlan> {
    let mut out = Vec::new();
    for direction in [Direction::Parent, Direction::Child] {
        let mut group: Vec<EdgePlan> = ctx
            .relations
            .iter()
            .filter(|r| match direction {
                Direction::Parent => r.child == row.table,
                Direction::Child => r.parent == row.table,
            })
            .map(|r| EdgePlan {
                relation: r.clone(),
                direction,
                outcome: edge_query(row, r, direction, ctx),
            })
            .collect();
        group.sort_by(|a, b| {
            a.target()
                .cmp(b.target())
                .then(a.relation.child_columns.cmp(&b.relation.child_columns))
        });
        out.extend(group);
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub enum EdgeStatus {
    NotLoaded,
    Loading,
    Loaded {
        /// Trace nodes the read returned, in order (rows already in the trace are reused).
        nodes: Vec<usize>,
        /// The read returned more rows than shown.
        more: bool,
    },
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct EdgeState {
    pub plan: EdgePlan,
    pub status: EdgeStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TraceNode {
    pub id: usize,
    pub row: TraceRow,
    /// Steps from the starting row.
    pub depth: usize,
    /// The node and edge label this row was first reached through.
    pub via: Option<(usize, String)>,
    pub edges: Vec<EdgeState>,
    /// Relations are not followed from this row because of [`Limits::max_depth`].
    pub depth_limited: bool,
}

/// One read the trace ran, for evidence.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryLogEntry {
    pub label: String,
    /// SQL with its parameters as comments ([`TraceQuery::display_sql`]).
    pub sql: String,
    pub rows: usize,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Trace {
    pub nodes: Vec<TraceNode>,
    pub log: Vec<QueryLogEntry>,
}

impl Trace {
    pub fn new(root: TraceRow, ctx: &PlanContext<'_>) -> Self {
        let mut trace = Self::default();
        trace.push(root, 0, None, ctx);
        trace
    }

    fn push(
        &mut self,
        row: TraceRow,
        depth: usize,
        via: Option<(usize, String)>,
        ctx: &PlanContext<'_>,
    ) -> usize {
        let id = self.nodes.len();
        let depth_limited = depth >= ctx.limits.max_depth;
        let edges = if depth_limited {
            Vec::new()
        } else {
            plan_edges(&row, ctx)
                .into_iter()
                .map(|plan| EdgeState {
                    plan,
                    status: EdgeStatus::NotLoaded,
                })
                .collect()
        };
        self.nodes.push(TraceNode {
            id,
            row,
            depth,
            via,
            edges,
            depth_limited,
        });
        id
    }

    pub fn root(&self) -> Option<&TraceNode> {
        self.nodes.first()
    }

    pub fn edge(&self, node: usize, edge: usize) -> Option<&EdgeState> {
        self.nodes.get(node)?.edges.get(edge)
    }

    /// The read for an edge that has not run yet, marking it as loading.
    pub fn start_edge(&mut self, node: usize, edge: usize) -> Option<TraceQuery> {
        let state = self.nodes.get_mut(node)?.edges.get_mut(edge)?;
        let EdgeOutcome::Ready(query) = &state.plan.outcome else {
            return None;
        };
        if !matches!(state.status, EdgeStatus::NotLoaded | EdgeStatus::Failed(_)) {
            return None;
        }
        state.status = EdgeStatus::Loading;
        Some(query.clone())
    }

    pub fn fail_edge(&mut self, node: usize, edge: usize, message: String) {
        if let Some(state) = self.nodes.get_mut(node).and_then(|n| n.edges.get_mut(edge)) {
            state.status = EdgeStatus::Failed(message);
        }
    }

    /// Adds the rows an edge returned (at most its row limit) and returns their node ids.
    pub fn finish_edge(
        &mut self,
        node: usize,
        edge: usize,
        rows: Vec<TraceRow>,
        ctx: &PlanContext<'_>,
    ) -> Vec<usize> {
        let Some((depth, label, limit)) = self.nodes.get(node).and_then(|n| {
            n.edges.get(edge).map(|e| {
                let limit = match &e.plan.outcome {
                    EdgeOutcome::Ready(q) => q.row_limit,
                    EdgeOutcome::Skipped(_) => 0,
                };
                (n.depth, e.plan.label(), limit)
            })
        }) else {
            return Vec::new();
        };
        let more = rows.len() > limit;
        let mut ids = Vec::new();
        for row in rows.into_iter().take(limit) {
            let identity = row.identity();
            let id = match self
                .nodes
                .iter()
                .find(|n| n.row.identity() == identity)
                .map(|n| n.id)
            {
                Some(existing) => existing,
                None => self.push(row, depth + 1, Some((node, label.clone())), ctx),
            };
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        if let Some(state) = self.nodes.get_mut(node).and_then(|n| n.edges.get_mut(edge)) {
            state.status = EdgeStatus::Loaded {
                nodes: ids.clone(),
                more,
            };
        }
        ids
    }

    pub fn record(&mut self, entry: QueryLogEntry) {
        self.log.push(entry);
    }

    /// Nodes in reading order: each row followed by the rows first reached from it, with
    /// their indent level.
    pub fn order(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        if self.nodes.is_empty() {
            return out;
        }
        let mut stack = vec![(0usize, 0usize)];
        let mut seen = vec![false; self.nodes.len()];
        while let Some((id, indent)) = stack.pop() {
            if std::mem::replace(&mut seen[id], true) {
                continue;
            }
            out.push((id, indent));
            let children: Vec<usize> = self.nodes[id]
                .edges
                .iter()
                .filter_map(|e| match &e.status {
                    EdgeStatus::Loaded { nodes, .. } => Some(nodes.clone()),
                    _ => None,
                })
                .flatten()
                .filter(|c| self.nodes[*c].via.as_ref().is_some_and(|(p, _)| *p == id))
                .collect();
            for c in children.into_iter().rev() {
                stack.push((c, indent + 1));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::shop;
    use crate::relations::relations;
    use ds_domain::Environment;

    fn row(tables: &[TableMeta], name: &str, cells: &[(&str, TypedValue)]) -> TraceRow {
        TraceRow::new(
            TableKey::new("public", name),
            cells.iter().map(|(c, _)| c.to_string()).collect(),
            cells.iter().map(|(_, v)| v.clone()).collect(),
            tables,
        )
    }

    fn order_row(tables: &[TableMeta]) -> TraceRow {
        row(
            tables,
            "orders",
            &[
                ("id", TypedValue::Int(1042)),
                ("customer_id", TypedValue::Int(7)),
                ("number", TypedValue::Text("A-1042".into())),
            ],
        )
    }

    #[test]
    fn plans_parents_then_children_with_bounded_sql() {
        let tables = shop();
        let rels = relations(&tables);
        let ctx = PlanContext {
            tables: &tables,
            relations: &rels,
            engine: EngineKind::Postgres,
            production: false,
            limits: Limits::for_environment(Environment::Dev, 30),
        };
        let plans = plan_edges(&order_row(&tables), &ctx);
        let labels: Vec<String> = plans.iter().map(EdgePlan::label).collect();
        assert_eq!(
            labels,
            [
                "customers via customer_id",
                "order_items via order_id",
                "payments via order_id"
            ]
        );
        let EdgeOutcome::Ready(q) = &plans[0].outcome else {
            panic!("parent edge is ready");
        };
        assert_eq!(
            q.sql,
            "SELECT * FROM \"public\".\"customers\" WHERE \"id\" = $1::text::bigint LIMIT 11"
        );
        assert_eq!(q.params, vec![TypedValue::Text("7".into())]);
    }

    #[test]
    fn production_skips_unindexed_children_with_a_reason() {
        let tables = shop();
        let rels = relations(&tables);
        let ctx = PlanContext {
            tables: &tables,
            relations: &rels,
            engine: EngineKind::Postgres,
            production: true,
            limits: Limits::for_environment(Environment::Production, 30),
        };
        let plans = plan_edges(&order_row(&tables), &ctx);
        assert!(matches!(plans[0].outcome, EdgeOutcome::Ready(_)));
        let EdgeOutcome::Skipped(reason) = &plans[1].outcome else {
            panic!("order_items.order_id has no index");
        };
        assert!(reason.contains("not followed on Production"), "{reason}");
    }

    #[test]
    fn empty_foreign_keys_are_skipped() {
        let tables = shop();
        let rels = relations(&tables);
        let ctx = PlanContext {
            tables: &tables,
            relations: &rels,
            engine: EngineKind::Sqlite,
            production: false,
            limits: Limits::for_environment(Environment::Local, 30),
        };
        let r = row(
            &tables,
            "orders",
            &[
                ("id", TypedValue::Int(1)),
                ("customer_id", TypedValue::Null),
            ],
        );
        let plans = plan_edges(&r, &ctx);
        assert_eq!(
            plans[0].outcome,
            EdgeOutcome::Skipped("customer_id is empty".into())
        );
    }

    #[test]
    fn expanding_reuses_rows_and_orders_the_tree() {
        let tables = shop();
        let rels = relations(&tables);
        let mut limits = Limits::for_environment(Environment::Dev, 30);
        limits.edge_rows = 2;
        let ctx = PlanContext {
            tables: &tables,
            relations: &rels,
            engine: EngineKind::Postgres,
            production: false,
            limits,
        };
        let mut trace = Trace::new(order_row(&tables), &ctx);
        assert!(trace.start_edge(0, 0).is_some());
        // Starting twice does nothing while loading.
        assert!(trace.start_edge(0, 0).is_none());
        let customer = row(&tables, "customers", &[("id", TypedValue::Int(7))]);
        let ids = trace.finish_edge(0, 0, vec![customer], &ctx);
        assert_eq!(ids, vec![1]);
        assert_eq!(trace.nodes[1].depth, 1);

        // The customer's orders include the starting order: reused, not duplicated.
        let edge = trace.nodes[1]
            .edges
            .iter()
            .position(|e| e.plan.target().name == "orders")
            .unwrap();
        trace.start_edge(1, edge).unwrap();
        let other = row(
            &tables,
            "orders",
            &[
                ("id", TypedValue::Int(2000)),
                ("customer_id", TypedValue::Int(7)),
            ],
        );
        let third = row(
            &tables,
            "orders",
            &[
                ("id", TypedValue::Int(3000)),
                ("customer_id", TypedValue::Int(7)),
            ],
        );
        let ids = trace.finish_edge(1, edge, vec![order_row(&tables), other, third], &ctx);
        assert_eq!(ids, vec![0, 2]);
        assert_eq!(
            trace.nodes[1].edges[edge].status,
            EdgeStatus::Loaded {
                nodes: vec![0, 2],
                more: true
            }
        );
        assert_eq!(trace.order(), vec![(0, 0), (1, 1), (2, 2)]);
    }

    #[test]
    fn depth_limit_stops_planning() {
        let tables = shop();
        let rels = relations(&tables);
        let mut limits = Limits::for_environment(Environment::Dev, 30);
        limits.max_depth = 0;
        let ctx = PlanContext {
            tables: &tables,
            relations: &rels,
            engine: EngineKind::Postgres,
            production: false,
            limits,
        };
        let trace = Trace::new(order_row(&tables), &ctx);
        assert!(trace.nodes[0].depth_limited);
        assert!(trace.nodes[0].edges.is_empty());
    }

    #[test]
    fn labels_use_the_key() {
        let tables = shop();
        assert_eq!(order_row(&tables).key_label(), "id 1042");
    }

    #[test]
    fn secret_keys_are_redacted_in_labels_and_planned_sql() {
        let mut sessions = crate::fixtures::table(
            "sessions",
            vec![
                crate::fixtures::col("token", "text"),
                crate::fixtures::col("customer_id", "bigint"),
            ],
            &["token"],
        );
        crate::fixtures::fk(&mut sessions, &["customer_id"], "customers", &["id"]);
        let mut tables = shop();
        tables.push(sessions);
        let rels = relations(&tables);
        let ctx = PlanContext {
            tables: &tables,
            relations: &rels,
            engine: EngineKind::Postgres,
            production: false,
            limits: Limits::for_environment(Environment::Dev, 30),
        };
        let session = row(
            &tables,
            "sessions",
            &[
                ("token", TypedValue::Text("s3cr3t-session".into())),
                ("customer_id", TypedValue::Int(7)),
            ],
        );
        assert_eq!(session.key_label(), "token [redacted]");

        // From the customer, the child edge to sessions binds no secret; a lookup by
        // token does, and its displayed SQL hides the value.
        let probe = crate::parse_probe("s3cr3t-session").unwrap();
        let cand = crate::lookup_candidates(&tables, &probe, false, 40)
            .candidates
            .into_iter()
            .find(|c| c.column == "token")
            .unwrap();
        let q = crate::lookup_query(EngineKind::Postgres, &tables, &cand, &probe, 20).unwrap();
        assert!(!q.display_sql().contains("s3cr3t"));

        assert!(q.display_sql().ends_with("-- $1 = [redacted]"));

        let mut trace = Trace::new(session, &ctx);
        trace.record(QueryLogEntry {
            label: "Lookup sessions.token".into(),
            sql: q.display_sql(),
            rows: 1,
            elapsed_ms: 1,
            error: None,
        });
        let md = crate::evidence_markdown(
            &crate::EvidenceContext {
                connection: "Shop".into(),
                engine: "PostgreSQL".into(),
                environment: "Dev".into(),
                readonly: true,
                captured_at: chrono::Utc::now(),
                probe: None,
                lookup: None,
            },
            &trace,
            &crate::timeline(&trace),
        );
        assert!(md.contains("sessions · token [redacted]"), "{md}");
        assert!(!md.contains("s3cr3t"), "{md}");
    }

    #[test]
    fn composite_identities_do_not_collide() {
        let mut link = crate::fixtures::table(
            "links",
            vec![
                crate::fixtures::col("a", "text"),
                crate::fixtures::col("b", "text"),
            ],
            &["a", "b"],
        );
        link.namespace = "public".into();
        let tables = vec![link];
        let one = row(
            &tables,
            "links",
            &[
                ("a", TypedValue::Text("x|y".into())),
                ("b", TypedValue::Text("z".into())),
            ],
        );
        let two = row(
            &tables,
            "links",
            &[
                ("a", TypedValue::Text("x".into())),
                ("b", TypedValue::Text("y|z".into())),
            ],
        );
        assert_ne!(one.identity(), two.identity());
        let null = row(
            &tables,
            "links",
            &[("a", TypedValue::Null), ("b", TypedValue::Text("z".into()))],
        );
        let text_null = row(
            &tables,
            "links",
            &[
                ("a", TypedValue::Text("NULL".into())),
                ("b", TypedValue::Text("z".into())),
            ],
        );
        assert_ne!(null.identity(), text_null.identity());
    }
}
