---
name: query-fix-sqlstate
description: Diagnose and fix a failed SQL statement from its database error, SQLSTATE, or error number. Use for Database Studio Fix and editor Fix requests.
license: MIT
metadata:
  tablex-tasks: fix editor-fix
  tablex-engines: any
  tablex-when: always
---
# Fixing a failed statement

Read the error first, find its class, then make the smallest change that fixes it. Keep the original intent, the same tables, and the same kind of statement: never turn a read into a write.

## Common causes by class
- `42P01` (PostgreSQL), 1146 / `42S02` (MySQL, MariaDB), `no such table` (SQLite): wrong table name, missing schema prefix, or wrong case. Pick the closest table in the schema; if none matches, say so.
- `42703`, 1054 / `42S22`, `no such column`: wrong column name, wrong table alias, or an alias used in `WHERE` that is only defined in `SELECT`. Use the schema's exact column name.
- `42601`, 1064 / `42000`, `syntax error`: dialect mismatch (for example `ILIKE` on MySQL, backticks on PostgreSQL, `LIMIT` inside a subquery on old MariaDB), a missing comma, or a reserved word used as an identifier that needs quoting.
- `42803` (grouping error) or 1055 (`ONLY_FULL_GROUP_BY`): add the column to `GROUP BY` or aggregate it.
- `42883` (undefined function) or `42804` / `22P02` (type mismatch, invalid input): cast explicitly or use the dialect's function name.
- `22012`: division by zero; guard with `NULLIF(denominator, 0)`.
- `23505`, 1062, `UNIQUE constraint failed`: the data conflicts with a unique key. Do not silently switch to an upsert; explain the conflict and offer a read that finds the duplicate.
- `23503`, 1451 / 1452, `FOREIGN KEY constraint failed`: a referenced row is missing or still referenced. Explain; offer a read that finds the related rows.
- `23502`, 1048, `NOT NULL constraint failed`: a required column has no value; ask for it in "answer".
- `40001`, `40P01`, 1213: serialization failure or deadlock. The SQL is usually fine; say that the user can re-run it, and never retry a write automatically.
- `57014`: the statement was cancelled or timed out; suggest a narrower filter or `LIMIT`.
- `42501`, 1142: permission denied. The SQL cannot fix this; explain that the profile lacks the privilege.

## Reply
- Put the one-sentence cause and the fix in the step's "rationale".
- If the error cannot be fixed from the schema shown, return `"steps": []` and explain why in "answer".
