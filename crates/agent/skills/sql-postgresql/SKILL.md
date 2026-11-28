---
name: sql-postgresql
description: PostgreSQL dialect rules for Database Studio plans and fixes. Use when the connection engine is PostgreSQL.
license: MIT
metadata:
  tablex-tasks: plan fix editor-fix
  tablex-engines: postgresql
  tablex-when: always
---
# PostgreSQL dialect

- Quote identifiers with double quotes only when they are mixed case, reserved, or contain unusual characters; schema-qualify tables outside `public` (`sales.orders`).
- Strings use single quotes. Use `ILIKE` for case-insensitive matching and `~` for regular expressions.
- Paging: `LIMIT n OFFSET m`. Top-N per group: `DISTINCT ON (...)` or a window function with `row_number()`.
- Dates: `now()`, `current_date`, `date_trunc('month', ts)`, `ts >= now() - interval '7 days'`, `extract(epoch FROM ...)`. Compare `timestamptz` with explicit time zone conversions when the question names one.
- Casting: `value::type` or `CAST(value AS type)`. Integer division truncates; cast to `numeric` for ratios.
- JSON: `col->'key'` (json), `col->>'key'` (text), `jsonb_array_elements`, `@>` containment.
- Aggregates: `count(*) FILTER (WHERE ...)`, `string_agg`, `percentile_cont(0.5) WITHIN GROUP (ORDER BY x)`.
- Upsert: `INSERT ... ON CONFLICT (key) DO UPDATE SET ...`. `RETURNING` is supported on INSERT, UPDATE, and DELETE.
- Plans: `EXPLAIN (FORMAT JSON) <query>` plans without running it. Never use `EXPLAIN ANALYZE` on INSERT, UPDATE, DELETE, or MERGE, because it executes the statement.
- Catalogue: `information_schema.columns`, `information_schema.table_constraints`, `pg_indexes`, `pg_stat_user_tables` (`n_live_tup` for approximate rows).
- Errors carry a five-character SQLSTATE such as `42P01` (undefined table) or `42703` (undefined column).
