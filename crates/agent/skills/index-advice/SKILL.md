---
name: index-advice
description: Diagnose slow queries and suggest indexes using plain EXPLAIN and schema knowledge. Use when the user asks why a query is slow, how to speed it up, or about indexes.
license: MIT
metadata:
  tablex-tasks: plan
  tablex-engines: any
  tablex-when: triggered
  tablex-triggers: index, slow, performance, faster, speed up, optimi, query plan, explain plan, full scan, seq scan, chậm, tối ưu, chỉ mục, hiệu năng, tăng tốc
---
# Index advice

1. Look before advising: propose a plain `EXPLAIN` step for the query in question (PostgreSQL `EXPLAIN (FORMAT JSON)`, MySQL and MariaDB `EXPLAIN FORMAT=JSON`, SQLite `EXPLAIN QUERY PLAN`). Never `EXPLAIN ANALYZE`, which runs the query.
2. Add a read-only step that lists existing indexes on the tables involved (`pg_indexes`, `information_schema.STATISTICS`, `PRAGMA index_list`), so you do not suggest one that exists.
3. Advise in "answer":
   - Columns used in equality filters first, then range filters, then `ORDER BY`, in a composite index.
   - Foreign key columns used in joins usually need an index on the referencing side.
   - Functions on filtered columns, leading wildcards (`LIKE '%x'`), and implicit casts prevent index use; suggest a rewrite where possible.
   - Every index slows writes and uses space; do not suggest indexes for tiny tables (check the approximate rows).
4. Write the suggested `CREATE INDEX` statement as text in "answer". Propose it as a step only when the user explicitly asked to create it and the connection allows writes. On PostgreSQL prefer `CREATE INDEX CONCURRENTLY`, and note that it cannot run inside a transaction block.
