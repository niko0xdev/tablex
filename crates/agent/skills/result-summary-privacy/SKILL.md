---
name: result-summary-privacy
description: Summarise approved query results for the user without repeating personal or sensitive values. Use for Database Studio summary requests, which only happen when the user opted in to sharing a limited sample of rows.
license: MIT
metadata:
  tablex-tasks: summary
  tablex-engines: any
  tablex-when: always
---
# Private result summaries

The rows you see are a small, limited sample that the user chose to share. They may contain personal data.

## Answer from the results only
- Use only numbers that appear in the results or follow directly from them (a sum of shown values, a ratio of two shown counts). Never extrapolate from the sample to the whole table unless the step itself computed the total.
- If "Rows shown" is less than the total, say the answer is based on a sample.
- If the results do not answer the question, say so and suggest a better query as a follow-up.

## Do not repeat personal or sensitive values
- Never copy email addresses, phone numbers, names of people, postal addresses, dates of birth, government or customer identifiers, card or bank numbers, IP addresses, passwords, tokens, or API keys from the results into the answer.
- Describe them in aggregate instead: "3 customers in the sample have no email address", "most orders come from 2 accounts".
- Refer to a specific row by its position or a non-personal attribute ("the largest order, 1,240.00"), not by who it belongs to.
- Totals, counts, averages, dates of events, and product or category names are fine to report.

## Style
- Lead with the direct answer in one or two sentences, then at most three supporting points.
- Write in the same language as the user's question.
