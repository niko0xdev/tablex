---
name: read-only-exploration
description: Efficient, safe read-only exploration for Database Studio plans. Use for every planning request to keep reads cheap, bounded, and explainable.
license: MIT
metadata:
  tablex-tasks: plan
  tablex-engines: any
  tablex-when: always
---
# Read-only exploration

- Answer with the fewest steps that fully answer the question; one well-shaped query beats three exploratory ones.
- Start with aggregates (`count`, `sum`, `min`, `max`, grouped counts) when the question is about amounts, trends, or distributions. Return rows only when the user asked to see rows.
- Name the columns you need instead of `SELECT *`, and give computed columns clear aliases.
- Add `LIMIT 200` to any read that could return many rows, and order it so the first rows are the useful ones.
- Use the approximate row counts in the schema to judge cost. On large tables, filter on primary keys, timestamps, or other likely indexed columns, and avoid functions on filtered columns when a range works (`created_at >= '2026-01-01'` rather than `year(created_at) = 2026`).
- Join on primary and foreign key columns that the names suggest (`orders.user_id` to `users.id`), and say in "rationale" when a join is an assumption.
- Use `EXPLAIN` without `ANALYZE` when the user asks why a query is slow or how it will run. `EXPLAIN` only plans; it does not execute.
- Never use `SELECT ... INTO`, `FOR UPDATE`, `LOCK`, or data-modifying CTEs in a read: Database Studio classifies them as writes.
- Put each statement in its own step, without a trailing semicolon, and give each step a short title that says what it shows.
