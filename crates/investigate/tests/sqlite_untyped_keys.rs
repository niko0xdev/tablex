//! A foreign key column declared without a type has no affinity in SQLite, so `7` and `'7'`
//! are different values. The planned child read must still find rows that store the key as
//! an integer (and as text), instead of reporting an empty relation.

use ds_domain::{
    ColumnSchema, Environment, ForeignKeyMeta, SchemaObjectKind, TableMeta, TypedValue,
};
use ds_investigate::{
    Direction, EdgeOutcome, Limits, PlanContext, TableKey, TraceRow, plan_edges, relations,
};
use rusqlite::Connection;
use rusqlite::types::Value;

/// Table metadata as SQLite reports it (`PRAGMA table_info` keeps the declared type,
/// which is empty for an untyped column).
fn describe(conn: &Connection, name: &str) -> TableMeta {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info(\"{name}\")"))
        .unwrap();
    let mut pk = Vec::new();
    let columns: Vec<ColumnSchema> = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(5)?,
            ))
        })
        .unwrap()
        .map(|r| {
            let (ordinal, col, data_type, pk_pos) = r.unwrap();
            if pk_pos > 0 {
                pk.push(col.clone());
            }
            ColumnSchema {
                name: col,
                data_type,
                nullable: pk_pos == 0,
                default_expr: None,
                is_primary_key: pk_pos > 0,
                is_unique: false,
                comment: None,
                ordinal: ordinal as usize,
            }
        })
        .collect();
    let mut fks = conn
        .prepare(&format!("PRAGMA foreign_key_list(\"{name}\")"))
        .unwrap();
    let foreign_keys = fks
        .query_map([], |r| {
            Ok(ForeignKeyMeta {
                name: format!("{name}_fk_{}", r.get::<_, i64>(0)?),
                columns: vec![r.get(3)?],
                referenced_namespace: Some("main".to_string()),
                referenced_table: r.get(2)?,
                referenced_columns: vec![r.get(4)?],
                on_delete: None,
                on_update: None,
            })
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    TableMeta {
        namespace: "main".to_string(),
        name: name.to_string(),
        kind: SchemaObjectKind::Table,
        columns,
        primary_key_columns: pk,
        indexes: Vec::new(),
        foreign_keys,
        ddl: None,
        ddl_warning: None,
        supports_rowid_fallback: false,
    }
}

fn bind(value: &TypedValue) -> Value {
    match value {
        TypedValue::Int(i) => Value::Integer(*i),
        TypedValue::Text(s) => Value::Text(s.clone()),
        other => panic!("unexpected parameter {other:?}"),
    }
}

#[test]
fn child_rows_are_found_through_an_untyped_foreign_key() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        // Legacy data: foreign keys are not enforced, so a key may be stored as text.
        "PRAGMA foreign_keys = OFF;
         CREATE TABLE customers (id INTEGER PRIMARY KEY, email TEXT);
         CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id REFERENCES customers(id));
         CREATE INDEX orders_customer ON orders (customer_id);
         INSERT INTO customers VALUES (7, 'ana@example.com'), (8, 'ben@example.com');
         INSERT INTO orders VALUES (1, 7), (2, '7'), (3, 8);",
    )
    .unwrap();
    let tables = vec![describe(&conn, "customers"), describe(&conn, "orders")];
    assert_eq!(tables[1].columns[1].data_type, "", "customer_id is untyped");

    let rels = relations(&tables);
    let ctx = PlanContext {
        tables: &tables,
        relations: &rels,
        engine: ds_domain::EngineKind::Sqlite,
        production: false,
        limits: Limits::for_environment(Environment::Local, 30),
    };
    let customer = TraceRow::new(
        TableKey::new("main", "customers"),
        vec!["id".into(), "email".into()],
        vec![
            TypedValue::Int(7),
            TypedValue::Text("ana@example.com".into()),
        ],
        &tables,
    );
    let plans = plan_edges(&customer, &ctx);
    let orders = plans
        .iter()
        .find(|p| p.direction == Direction::Child && p.target().name == "orders")
        .expect("orders refer to customers");
    let EdgeOutcome::Ready(query) = &orders.outcome else {
        panic!("edge is followed: {:?}", orders.outcome);
    };

    let mut stmt = conn.prepare(&query.sql).unwrap();
    let params: Vec<Value> = query.params.iter().map(bind).collect();
    let ids: Vec<i64> = stmt
        .query_map(rusqlite::params_from_iter(params), |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(ids, vec![1, 2], "{}", query.sql);

    // The index on the untyped column still serves the read.
    let plan: Vec<String> = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {}", query.sql))
        .unwrap()
        .query_map(
            rusqlite::params_from_iter(query.params.iter().map(bind)),
            |r| r.get::<_, String>(3),
        )
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(
        plan.iter().any(|d| d.contains("orders_customer")),
        "{plan:?}"
    );
}
