# Troubleshoot local agents

Start with the [sample SQLite walkthrough](../using-local-agents.md#run-a-first-read). It isolates the CLI and planning flow from network database and tunnel configuration.

| What you see | What to check |
| --- | --- |
| Agent missing from the picker | Run `command -v <cli>` and the CLI's version command in Terminal. TableX scans common installation folders as well as its process PATH. A shell alias, function, or shell-only PATH entry may be invisible to a Finder-launched app. Choose **Settings › AI & agents › Re-scan** after installing the executable. |
| Agent found but sign-in or provider error | Open the same CLI in Terminal, complete its own sign-in or provider setup, and try a plain test question. Check the model selected in TableX and whether your account can use it. TableX does not collect provider API keys. |
| Unknown option or empty reply | Record the CLI version and compare it with the [launch hardening notes](../agent-launch-hardening.md). Try the sample again after installing a compatible CLI or choosing another supported agent. |
| Planning times out | Try a small query against the sample, then check CLI responsiveness and provider access. **Agent timeout** applies to the CLI request. SQL has its own connection timeout settings. **Stop** cancels the current planning request. |
| Plan refers to a missing table or column | Confirm the profile, connection, and schema in the workspace. Connect or refresh metadata and ask again with the desired table named explicitly. A CLI plan can be incorrect even with valid metadata. |
| A read fails or a write is blocked | Inspect the SQL, connection status, database permissions, and the environment and read-only flags. Production enforces Plan mode and blocks agent writes. A read-only profile also blocks agent writes. |
| Rows are visible but no summary appears | Check **Share result rows with the agent** and whether the remaining proposed steps have been run or skipped. Inspect any summary error independently of the SQL result. |

## Report a reproducible problem

Record the TableX version, macOS version, agent CLI version, database engine, and whether the failure occurred during planning, review, or execution. Reproduce with the disposable example and describe the action and visible error. Redact credentials, hostnames, prompt contents, SQL literals, and private rows before attaching logs or screenshots. Use [private vulnerability reporting](../../SECURITY.md) for security issues.
