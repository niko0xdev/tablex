---
name: sql-sqlite
description: SQLite dialect rules for Database Studio plans and fixes. Use when the connection engine is SQLite.
license: MIT
metadata:
  tablex-tasks: plan fix editor-fix
  tablex-engines: sqlite
  tablex-when: always
---
# SQLite dialect

- Quote identifiers with double quotes when needed. Tables live in `main` unless another database is attached; do not qualify `main` tables.
- Types are dynamic (type affinity): a column declared `INTEGER` can still hold text. Compare with care and cast with `CAST(x AS INTEGER)` when the data may be mixed.
- There is no native date type. Dates are usually ISO 8601 text or Unix seconds: use `date()`, `datetime()`, `strftime('%Y-%m', col)`, `datetime('now', '-7 days')`, or `unixepoch()`.
- `LIKE` is case-insensitive for ASCII only. There is no `ILIKE` and no regular expression operator by default.
- Paging: `LIMIT n OFFSET m`. Window functions and CTEs are available; `RIGHT` and `FULL OUTER JOIN` need SQLite 3.39 or later.
- Conditional counts: `count(*) FILTER (WHERE ...)` or `sum(condition)`.
- Upsert: `INSERT ... ON CONFLICT(key) DO UPDATE SET ...`. `RETURNING` works on INSERT, UPDATE, and DELETE (3.35 and later).
- JSON: `json_extract(col, '$.key')`, `col ->> '$.key'` (3.38 and later), `json_each`.
- Plans: `EXPLAIN QUERY PLAN <query>` describes the plan without running it.
- Catalogue: `sqlite_schema` (or `sqlite_master`), read-only `PRAGMA table_info(t)`, `PRAGMA index_list(t)`, `PRAGMA foreign_key_list(t)`. Never propose pragmas that change state.
- `ALTER TABLE` is limited (rename, add column, drop column in 3.35 and later); bigger changes need a table rebuild, which is a migration, not a plan step.
- Errors are messages such as `no such table: x`, `no such column: y`, `UNIQUE constraint failed`, and `near "x": syntax error`.
