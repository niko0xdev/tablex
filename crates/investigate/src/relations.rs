//! Relations between tables: declared foreign keys, plus relations inferred from column
//! names (`customer_id` → `customers.id`) for schemas that do not declare them. Inferred
//! relations are always labelled as such.

use crate::sql;
use crate::{TableKey, find_table};
use ds_domain::TableMeta;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelationOrigin {
    /// A foreign key constraint, by name.
    Declared { name: String },
    /// No constraint exists; the column name and types suggest the relation.
    Inferred,
}

/// `child.child_columns` refers to `parent.parent_columns`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    pub child: TableKey,
    pub child_columns: Vec<String>,
    pub parent: TableKey,
    pub parent_columns: Vec<String>,
    pub origin: RelationOrigin,
}

impl Relation {
    /// `orders.customer_id → customers.id`.
    pub fn label(&self) -> String {
        format!(
            "{}.{} → {}.{}",
            self.child.name,
            self.child_columns.join(", "),
            self.parent.name,
            self.parent_columns.join(", ")
        )
    }

    pub fn is_inferred(&self) -> bool {
        self.origin == RelationOrigin::Inferred
    }
}

/// Table names tried for `<base>_id`: the base itself and its plural (`customer` →
/// `customers`, `category` → `categories`, `box` → `boxes`).
fn table_names_for(base: &str) -> Vec<String> {
    let mut out = vec![base.to_string(), format!("{base}s")];
    if let Some(stem) = base.strip_suffix('y') {
        out.push(format!("{stem}ies"));
    }
    if base.ends_with('s') || base.ends_with('x') || base.ends_with("ch") || base.ends_with("sh") {
        out.push(format!("{base}es"));
    }
    out
}

/// Every declared relation among `tables`, then inferred ones for `<name>_id` columns that
/// no foreign key covers, when exactly one table named after it has a single-column primary
/// key of the same type family.
pub fn relations(tables: &[TableMeta]) -> Vec<Relation> {
    let mut out = Vec::new();
    for meta in tables {
        let child = TableKey::of(meta);
        for fk in &meta.foreign_keys {
            if fk.columns.is_empty() || fk.columns.len() != fk.referenced_columns.len() {
                continue;
            }
            out.push(Relation {
                child: child.clone(),
                child_columns: fk.columns.clone(),
                parent: TableKey::new(
                    fk.referenced_namespace
                        .clone()
                        .unwrap_or_else(|| meta.namespace.clone()),
                    fk.referenced_table.clone(),
                ),
                parent_columns: fk.referenced_columns.clone(),
                origin: RelationOrigin::Declared {
                    name: fk.name.clone(),
                },
            });
        }
    }

    for meta in tables {
        let child = TableKey::of(meta);
        for col in &meta.columns {
            let lower = col.name.to_ascii_lowercase();
            let Some(base) = lower.strip_suffix("_id") else {
                continue;
            };
            if base.is_empty()
                || meta
                    .foreign_keys
                    .iter()
                    .any(|fk| fk.columns.contains(&col.name))
                || (meta.primary_key_columns.len() == 1 && meta.primary_key_columns[0] == col.name)
            {
                continue;
            }
            let family = sql::family(&col.data_type);
            if family == sql::TypeFamily::Other {
                continue;
            }
            let names = table_names_for(base);
            let matches: Vec<&TableMeta> = tables
                .iter()
                .filter(|p| names.contains(&p.name.to_ascii_lowercase()))
                .filter(|p| p.primary_key_columns.len() == 1)
                .filter(|p| {
                    p.columns
                        .iter()
                        .find(|c| c.name == p.primary_key_columns[0])
                        .is_some_and(|c| sql::family(&c.data_type) == family)
                })
                .collect();
            // Prefer the child's own namespace; give up when still ambiguous.
            let same_ns: Vec<&&TableMeta> = matches
                .iter()
                .filter(|p| p.namespace == meta.namespace)
                .collect();
            let parent = match (same_ns.as_slice(), matches.as_slice()) {
                ([one], _) => **one,
                ([], [one]) => *one,
                _ => continue,
            };
            out.push(Relation {
                child: child.clone(),
                child_columns: vec![col.name.clone()],
                parent: TableKey::of(parent),
                parent_columns: parent.primary_key_columns.clone(),
                origin: RelationOrigin::Inferred,
            });
        }
    }
    out
}

/// True when an equality read on `columns` of `table` can use an index: the first column
/// leads the primary key or an index. Unknown tables count as not indexed.
pub(crate) fn columns_indexed(tables: &[TableMeta], table: &TableKey, columns: &[String]) -> bool {
    let Some(meta) = find_table(tables, table) else {
        return false;
    };
    columns
        .first()
        .is_some_and(|c| crate::lookup::leading_indexed(meta, c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{col, shop, table};

    #[test]
    fn declared_and_inferred_relations() {
        let rels = relations(&shop());
        let labels: Vec<String> = rels.iter().map(Relation::label).collect();
        assert!(labels.contains(&"orders.customer_id → customers.id".to_string()));
        assert!(labels.contains(&"order_items.order_id → orders.id".to_string()));
        let payments = rels
            .iter()
            .find(|r| r.child.name == "payments")
            .expect("payments.order_id is inferred");
        assert!(payments.is_inferred());
        assert_eq!(payments.parent.name, "orders");
        // Declared relations are never duplicated by inference.
        assert_eq!(
            rels.iter()
                .filter(|r| r.child.name == "orders" && r.child_columns == ["customer_id"])
                .count(),
            1
        );
    }

    #[test]
    fn inference_needs_matching_key_types_and_one_candidate() {
        let mut tables = shop();
        // A text `order_id` cannot point at a bigint key.
        tables.push(table(
            "refunds",
            vec![col("id", "bigint"), col("order_id", "text")],
            &["id"],
        ));
        let rels = relations(&tables);
        assert!(!rels.iter().any(|r| r.child.name == "refunds"));
    }

    #[test]
    fn plural_forms() {
        assert!(table_names_for("category").contains(&"categories".to_string()));
        assert!(table_names_for("box").contains(&"boxes".to_string()));
        assert!(table_names_for("user").contains(&"users".to_string()));
    }

    #[test]
    fn index_check_uses_the_leading_column() {
        let tables = shop();
        let orders = TableKey::new("public", "orders");
        let items = TableKey::new("public", "order_items");
        assert!(columns_indexed(
            &tables,
            &orders,
            &["customer_id".to_string()]
        ));
        assert!(!columns_indexed(&tables, &items, &["order_id".to_string()]));
        assert!(!columns_indexed(
            &tables,
            &TableKey::new("public", "missing"),
            &["id".to_string()]
        ));
    }
}
