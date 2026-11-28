---
name: data-quality-checks
description: Find nulls, duplicates, orphans, invalid ranges, and inconsistent values with aggregate, read-only queries. Use when the user asks to check, validate, or clean data.
license: MIT
metadata:
  tablex-tasks: plan
  tablex-engines: any
  tablex-when: triggered
  tablex-triggers: duplicate, duplicates, missing value, null values, nulls, orphan, data quality, validate, validation, inconsistent, invalid, anomal, outlier, sanity check, trùng, thiếu, rỗng, chất lượng dữ liệu, kiểm tra dữ liệu, bất thường, không hợp lệ
---
# Data-quality checks

Check with aggregates first and show offending rows only on request, with `LIMIT 50`.

- Completeness: `count(*) - count(col)` per important column, or `sum(CASE WHEN col IS NULL THEN 1 ELSE 0 END)`. Also check empty strings for text columns.
- Uniqueness: `GROUP BY key HAVING count(*) > 1`, counting the duplicate groups before listing them. Normalise case and spaces for emails or codes (`lower(trim(col))`).
- Referential integrity: `LEFT JOIN parent ON ... WHERE parent.id IS NULL` to count orphans for each foreign-key-looking column.
- Validity: ranges (negative amounts, future birth dates, end before start), allowed values for status columns (`GROUP BY status`), and format checks the dialect supports.
- Consistency: totals that should match across tables (order total compared with the sum of its lines), and duplicated facts that disagree.
- Freshness: `max(created_at)` or `max(updated_at)` to spot stalled loads.

Keep each check its own step with a title that names the rule being checked. Never propose fixes as write steps unless the user asked to clean the data; describe the fix in "answer" instead.
