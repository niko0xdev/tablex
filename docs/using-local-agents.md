# Use a local agent in TableX

TableX opens an agent CLI installed on your Mac and displays the plan it returns. You can inspect the SQL, run a read, or review a change in the same workspace. TableX runs the query using its existing database connection.

Your CLI handles authentication and model selection. The model may run locally or remotely, depending on the CLI and provider configuration that TableX supports. Remote providers can receive prompts and may charge for usage.

## Set up an agent

1. Install a supported CLI using its own installation guide. Open it in Terminal and configure its account or provider there. Test with a simple question before opening TableX.
2. In TableX, open **Settings › AI & agents**. Under **Agents on this Mac**, choose **Re-scan** if you just installed or updated the CLI.
3. Select a **Default agent** for new chats. Each chat keeps its starting agent. Set a per-agent model in the same settings page if you need a specific model.
4. Keep **Default mode** on **Plan** for the first run. Keep **Share result rows with the agent** off to view results in TableX without sending a result sample for summarisation.

| Agent | Check the CLI in Terminal | Setup |
| --- | --- | --- |
| Claude Code | `claude --version` | [Claude Code quickstart](https://code.claude.com/docs/en/quickstart) |
| Codex CLI | `codex --version` | [Codex CLI README](https://github.com/openai/codex) |
| OpenCode | `opencode --version` | [OpenCode documentation](https://opencode.ai/docs/) |
| Gemini CLI | `gemini --version` | [Gemini CLI README](https://github.com/google-gemini/gemini-cli) |
| Pi | `pi --version` | [Pi README](https://github.com/earendil-works/pi) |
| Goose | `goose --version` | [Goose documentation](https://goose-docs.ai/) |

Detection confirms that TableX can find the binary. A successful run also depends on the CLI version, sign-in, the selected model, and applicable provider access. The [verification ledger](LEDGER.md) records the combinations tested in TableX.

## Run a first read

1. Create the [sample SQLite file](../README.md#try-it-with-sqlite). Add it as a SQLite connection and choose **Save and connect**.
2. Open a new chat for that connection. Confirm the database and agent in the composer or **Context** panel.
3. Ask “What is the total order amount by region? Return one row per region, highest total first.”
4. Inspect the proposed SQL. It should group `orders` by `region` and aggregate `amount`. Choose **Run step** to execute the read, **Skip** to leave out a step, or **Open in editor** to inspect it in the SQL workspace.

The sample should return these totals.

| Region | Order amount |
| --- | ---: |
| London | 200 |
| Manchester | 150 |

You can also run the equivalent SQL in the editor.

```sql
SELECT region, SUM(amount) AS total
FROM orders
GROUP BY region
ORDER BY total DESC;
```

Follow up with “Count the orders for each region and show the count next to the total.” Follow-up planning can include earlier questions and proposed SQL from the same chat. Inspect the new plan before executing it.

## Choose how steps run

| Context | Reads | Writes |
| --- | --- | --- |
| Plan mode on a writable profile | Select **Run step** for each read | Open **Review change…** and approve the write |
| Act mode on a writable profile | Eligible reads run automatically | Open **Review change…** and approve the write |
| Read-only profile | Plan or Act determines how reads run | Blocked |
| Production profile | Plan mode is enforced | Blocked in the Agent workflow |

To practise write review, use a disposable, writable copy of the sample database. Ask “Propose changing order 1's amount to 125.” Check the connection, target table, filter, and value in **Review change**. Dismiss the dialog to leave the row unchanged, or approve it and verify with `SELECT amount FROM orders WHERE id = 1;`. When the review asks for a confirmation word for a destructive change, type the word shown in the dialog before approving it.

If a write fails with an uncertain transaction outcome, inspect the database state before issuing another write. TableX does not automatically retry writes.

## See what goes to the CLI

- A planning request can contain the question, connection name and environment, schema metadata, recent questions and SQL proposals, and TableX's built-in guidance for the task. Avoid placing secrets or sensitive records in prompts or SQL literals.
- **Share result rows with the agent** enables a separate summary request after the plan finishes. It can include SQL, column names, and a capped sample of rows per finished step. Use **Row limit per step** to control the sample. The off setting keeps returned rows out of these agent summary requests.
- SQL repair uses the query and its error context. Review the query and error for sensitive content before requesting a repair.
- TableX uses macOS Keychain for saved connection credentials. The planning prompt does not include those credentials.

Use the [agent troubleshooting guide](runbooks/local-agents.md) for common problems and the [architecture guide](architecture/local-agent.md) for the data flow.
