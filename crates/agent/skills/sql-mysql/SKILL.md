---
name: sql-mysql
description: MySQL 8 dialect rules for Database Studio plans and fixes. Use when the connection engine is MySQL.
license: MIT
metadata:
  tablex-tasks: plan fix editor-fix
  tablex-engines: mysql
  tablex-when: always
---
# MySQL 8 dialect

- Quote identifiers with backticks only when needed (reserved words, spaces, mixed characters). A schema is a database: qualify as `db.table`.
- Strings use single quotes. Default collations are usually case-insensitive, so `=` and `LIKE` ignore case unless the column uses a binary or `_cs` collation.
- Paging: `LIMIT n OFFSET m` (or `LIMIT m, n`). Window functions and CTEs (`WITH`, `WITH RECURSIVE`) are available in MySQL 8.
- Dates: `NOW()`, `CURDATE()`, `DATE_FORMAT(ts, '%Y-%m')`, `ts >= NOW() - INTERVAL 7 DAY`, `TIMESTAMPDIFF(unit, a, b)`.
- JSON: `col->'$.key'`, `col->>'$.key'`, `JSON_EXTRACT`, `JSON_TABLE`.
- Conditional counts: `SUM(condition)` or `COUNT(CASE WHEN ... THEN 1 END)`; there is no `FILTER` clause.
- Upsert: `INSERT ... ON DUPLICATE KEY UPDATE col = VALUES(col)` (or a row alias `AS new`). There is no `RETURNING`.
- With `ONLY_FULL_GROUP_BY` (the default), every selected non-aggregated column must be in `GROUP BY`.
- Plans: `EXPLAIN FORMAT=JSON <query>` or `EXPLAIN FORMAT=TREE <query>` plans without running it. `EXPLAIN ANALYZE` executes the statement; never use it on a write.
- Catalogue: `information_schema.COLUMNS`, `information_schema.STATISTICS` (indexes), `information_schema.TABLES` (`TABLE_ROWS` is an estimate).
- DDL in MySQL commits implicitly and cannot be rolled back.
- Errors carry a number and an SQLSTATE, for example 1146 (`42S02`, unknown table), 1054 (`42S22`, unknown column), 1064 (`42000`, syntax), 1062 (`23000`, duplicate key).
