---
name: sql-mariadb
description: MariaDB dialect rules for Database Studio plans and fixes, including where MariaDB differs from MySQL 8. Use when the connection engine is MariaDB.
license: MIT
metadata:
  tablex-tasks: plan fix editor-fix
  tablex-engines: mariadb
  tablex-when: always
---
# MariaDB dialect

MariaDB is close to MySQL 8, with these differences that often break generated SQL:

- Identifiers: backticks when needed; qualify as `db.table`. Collations are usually case-insensitive.
- Paging: `LIMIT n OFFSET m`. Window functions and CTEs, including `WITH RECURSIVE`, are available from MariaDB 10.2.
- JSON is stored as `LONGTEXT` with a validity check. Use `JSON_VALUE(col, '$.key')` and `JSON_EXTRACT`; the `->` and `->>` operators are not available in MariaDB.
- `JSON_TABLE` exists only from 10.6; prefer `JSON_VALUE` for single values.
- `RETURNING` is supported on `INSERT` and `DELETE` (10.5 and later) but not on `UPDATE`.
- Upsert: `INSERT ... ON DUPLICATE KEY UPDATE col = VALUES(col)`; the MySQL 8 row alias form (`AS new`) is not supported.
- Sequences exist (`CREATE SEQUENCE`, `NEXTVAL(seq)`), alongside `AUTO_INCREMENT`.
- Plans: `EXPLAIN FORMAT=JSON <query>` plans without running it. `ANALYZE <statement>` executes the statement; never use it on a write.
- Dates: `NOW()`, `CURDATE()`, `DATE_FORMAT`, `ts >= NOW() - INTERVAL 7 DAY`.
- Conditional counts: `SUM(condition)`; there is no `FILTER` clause.
- Catalogue: `information_schema.COLUMNS`, `information_schema.STATISTICS`, `information_schema.TABLES` (estimated `TABLE_ROWS`).
- DDL commits implicitly and cannot be rolled back.
- Error numbers match MySQL for common cases: 1146 unknown table, 1054 unknown column, 1064 syntax, 1062 duplicate key.
