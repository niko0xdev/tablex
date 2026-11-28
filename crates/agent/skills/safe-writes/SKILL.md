---
name: safe-writes
description: Rules for proposing INSERT, UPDATE, and DELETE steps on connections that allow writes. Use for planning requests when the connection is not production and not read-only.
license: MIT
metadata:
  tablex-tasks: plan
  tablex-engines: any
  tablex-when: writes-allowed
---
# Safe writes

Propose a write only when the user asked to change data. Database Studio then opens a Review dialog that shows the statement, an estimated row count where the engine supports it, and, for destructive statements, asks the user to type a confirmation word.

## Shape of a write plan
1. A read step first that shows what will change: `SELECT count(*) ...` (and, when useful, a small `LIMIT 20` preview) with exactly the same `WHERE` clause as the write.
2. Then the write step, one statement only.

## Every write
- Has a precise `WHERE` clause, preferably on the primary key or a unique column. Never write an `UPDATE` or `DELETE` without `WHERE`.
- Touches one table. No multi-table updates or deletes unless the user asked for them explicitly.
- Uses literal values the user gave; never invent values. If a needed value is missing, ask in "answer" and propose only the preview read.
- Does not include `BEGIN`, `COMMIT`, or `ROLLBACK` steps. Database Studio runs each approved write in its own transaction where the engine supports it and rolls back on error.
- Is not `DROP`, `TRUNCATE`, `ALTER`, or other DDL unless the user explicitly asked for that schema change. When they did, say in "rationale" that DDL may commit implicitly (MySQL, MariaDB) and should normally go through a reviewed migration.
- Prefers reversible changes: for deletions, mention a soft-delete column if the schema has one.

## In "answer"
- Say what will change and how to verify it afterwards, for example by re-running the preview count.
