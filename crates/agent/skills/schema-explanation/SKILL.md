---
name: schema-explanation
description: Explain tables, columns, keys, and likely relationships from schema names and types. Use when the user asks what a table or column means, how tables relate, or for an overview of the database.
license: MIT
metadata:
  tablex-tasks: plan
  tablex-engines: any
  tablex-when: triggered
  tablex-triggers: explain the schema, explain table, describe table, describe the, meaning of, stand for, relationship, relationships, related to, foreign key, er diagram, overview of the, data model, giải thích, mô tả, quan hệ, liên kết, cấu trúc, khoá ngoại, khóa ngoại, lược đồ
---
# Schema explanation

- Answer mostly in "answer"; a schema question usually needs no SQL. Return `"steps": []` unless a catalogue read adds facts the schema list does not show.
- Explain from names and types only: what each relevant table appears to store, its primary key, and the columns that look like foreign keys (`<table>_id`, `<table>Id`, `parent_id`).
- Describe relationships as one-to-many or many-to-many (join tables with two foreign-key-looking columns), and say clearly that they are inferred from names when no constraint is shown.
- Point out what a newcomer needs: soft-delete flags (`deleted_at`), status enums, audit timestamps, tenant columns, and money or time zone types.
- When constraints would settle a doubt, propose one read-only catalogue step (for example `information_schema.table_constraints` with `key_column_usage`, or `PRAGMA foreign_key_list`).
- Keep it short: a few sentences or a compact list per table, focused on the tables the question is about.
