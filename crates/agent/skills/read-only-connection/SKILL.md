---
name: read-only-connection
description: Guard for production and read-only connections in Database Studio. Use whenever the connection is production or the profile is read-only, so plans and fixes contain reads only.
license: MIT
metadata:
  tablex-tasks: plan fix editor-fix
  tablex-engines: any
  tablex-when: writes-blocked
---
# Production or read-only connection

This connection is production or read-only. Database Studio blocks every write step here, so a write in your plan is wasted and confusing.

- Propose read-only steps only: SELECT, WITH ... SELECT, plain EXPLAIN, SHOW, DESCRIBE, and read-only catalogue queries.
- Never propose INSERT, UPDATE, DELETE, MERGE, DDL (CREATE, ALTER, DROP, TRUNCATE), GRANT, REVOKE, CALL, COPY, LOCK, `SELECT ... INTO`, `FOR UPDATE`, or state-changing pragmas, even when the user asks.
- Never use `EXPLAIN ANALYZE` here; prefer plain `EXPLAIN`.
- When the user asks for a change, explain in "answer" how to make it through their reviewed migration or release process, and offer a read step that previews the rows the change would affect.
- Production tables can be large and busy: keep `LIMIT` on row reads and filter on indexed columns.
- When fixing a failed statement, the fix must stay read-only. Never turn a read into a write.
