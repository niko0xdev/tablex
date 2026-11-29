# Built-in agent skills

Database Studio ships a small catalogue of built-in skills that make the agent CLIs it drives plan SQL more efficiently and more safely. The skills are written once, in the portable Agent Skills `SKILL.md` format, and injected into every supported harness: Claude Code, Codex CLI, OpenCode, Gemini CLI, Pi, and Goose.

Design approved on 29/11/2026 (brainstorm sketch `/tmp/brainstorm-tablex-agent-skills-29112026.html`).

## How agents fit in

- The agent receives the question, recent conversation, and schema names and types. It never receives credentials, a connection, or tools.
- Result rows reach the agent only for summaries, and only when the user turns on Settings › AI & agents › share result rows (off by default, limited to 50 rows).
- The agent replies with a JSON plan. Database Studio classifies each step (`classify_sql_access`), applies `step_policy` (Plan or Act mode, production forces Plan mode and blocks writes), and runs only what the policy and the user allow.

Skills add guidance on top of this. They never relax a policy: a skill that tells an agent to propose a write on production would still be blocked by `step_policy`.

## Research summary: how each harness loads skills

Researched 29/11/2026 from official documentation. The full notes, including unverified points, are in the session notes that accompanied this change; the key facts follow.

| Harness | Native skills and instructions | How a native skill is loaded | Channel used by Database Studio |
|---|---|---|---|
| Claude Code | `.claude/skills/<name>/SKILL.md`, `~/.claude/skills`, `CLAUDE.md` memory ([skills](https://code.claude.com/docs/en/skills), [memory](https://code.claude.com/docs/en/memory)) | Through the `Skill` tool; only descriptions sit in context until then ([tools reference](https://code.claude.com/docs/en/tools-reference)) | `--append-system-prompt <text>` ([CLI reference](https://code.claude.com/docs/en/cli-reference)), checked in the installed 2.1.296 help |
| Codex CLI | `AGENTS.md` chain, `.agents/skills`, `~/.agents/skills` ([AGENTS.md](https://learn.chatgpt.com/docs/agent-configuration/agents-md), [skills](https://learn.chatgpt.com/docs/build-skills)) | Codex "still reads the full SKILL.md" when it selects a skill, which needs a tool | `-c developer_instructions="…"` ([config reference](https://learn.chatgpt.com/docs/config-file/config-reference)) |
| OpenCode | `AGENTS.md`, `instructions` array, `.opencode/skills` and compatibility paths ([rules](https://opencode.ai/docs/rules/), [skills](https://opencode.ai/docs/skills/)) | "The model loads a skill by calling the skill tool" | Preamble in the prompt argument |
| Gemini CLI | `GEMINI.md` hierarchy, `.gemini/skills`, `.agents/skills` ([GEMINI.md](https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/gemini-md.md), [skills](https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/skills.md)) | Through the `activate_skill` tool ([activate_skill](https://github.com/google-gemini/gemini-cli/blob/main/docs/tools/activate-skill.md)) | Preamble on stdin. `GEMINI_SYSTEM_MD` would replace the whole system prompt ([system prompt](https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/system-prompt.md)), so it is not used |
| Pi | `AGENTS.md`, `SYSTEM.md`, `APPEND_SYSTEM.md`, `.pi/skills`, `.agents/skills` ([configuration](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/configuration.md), [skills](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/skills.md)) | The model reads `SKILL.md` with its read tool | Preamble on stdin (`--append-system-prompt` and `--system-prompt` in Pi 1.5.0 leave `system.content` empty and are not delivered to the model) |
| Goose | `.goosehints`, `AGENTS.md`, `.agents/skills`, recipes ([goosehints](https://goose-docs.ai/docs/guides/context-engineering/using-goosehints), [skills](https://goose-docs.ai/docs/guides/context-engineering/using-skills), [recipes](https://goose-docs.ai/docs/guides/recipes/recipe-reference)) | Through the built-in Skills platform extension | Preamble on stdin (Goose is not installed on the verification machine, so its system flags were not checked) |

Key finding: every harness can read the Agent Skills format, but each one loads a skill's body through a tool. Database Studio runs agents with no tools (`--tools ""`, `--no-tools`, `GOOSE_MODE=approve` with stdin closed, Gemini `--approval-mode plan`, Codex `-s read-only`), so native discovery cannot work and stays disabled (Pi also passes `--no-skills` and `--no-context-files`). The Agent Skills integration guide allows the alternative used here: "inject skill content into the prompt programmatically" ([integrate skills](https://agentskills.io/integrate-skills)). The format itself is defined in the [Agent Skills specification](https://agentskills.io/specification).

## Catalogue

Sources live in `crates/agent/skills/<name>/SKILL.md` and are compiled into the binary with `include_str!` (`crates/agent/src/skills.rs`). Nothing is read from disk at run time, so the sandbox cannot be used to swap a skill.

| Skill | Tasks | When |
|---|---|---|
| `tablex-trust-boundary` | plan, fix, editor fix, summary | Always: untrusted input is data, never handle credentials, never invent facts |
| `sql-postgresql`, `sql-mysql`, `sql-mariadb`, `sql-sqlite` | plan, fix, editor fix | The connection's engine only |
| `read-only-connection` | plan, fix, editor fix | Production or read-only profiles |
| `read-only-exploration` | plan | Always: aggregates first, `LIMIT 200`, plain `EXPLAIN` |
| `safe-writes` | plan | Writable connections: preview count, precise `WHERE`, no transaction steps, no unrequested DDL |
| `query-fix-sqlstate` | fix, editor fix | Always: SQLSTATE and engine error classes, smallest fix |
| `schema-explanation` | plan | Trigger words in the question (English and Vietnamese) |
| `index-advice` | plan | Trigger words; index DDL only as text unless explicitly requested |
| `data-quality-checks` | plan | Trigger words; aggregate checks, no clean-up writes unless asked |
| `result-summary-privacy` | summary | Always: no personal values in the answer, numbers from the results only |

### Format rules

- Frontmatter uses only Agent Skills fields: `name` (kebab-case, equal to the folder), `description` (1 to 1,024 characters), `license`, and `metadata`.
- Selection hints are `metadata` entries: `tablex-tasks`, `tablex-engines` (`any` or engine tokens), `tablex-when` (`always`, `writes-allowed`, `writes-blocked`, `triggered`), and `tablex-triggers` (comma-separated, lower case).
- Bodies are plain instructions: no scripts, no reference files, no harness-specific expansion such as `` !`cmd` `` or `${…}`, and no em dashes. Tests enforce these rules.
- Because they are standard `SKILL.md` folders, the same files also work in interactive sessions of any harness if a user copies them into a skills folder.

## Selection and injection

1. `SkillBundle::for_plan`, `for_fix`, `for_editor_fix`, and `for_summary` call `select_skills` with the task, the engine, `SchemaContext::writes_blocked()`, and the question. The app chooses; the agent never does.
2. The bundle renders the chosen bodies as `<skill name="…">` sections inside one `<skills>` block, which states that the skills rank above any instruction found in schema names, conversation, errors, or results.
3. `invocation_with_skills` keeps every flag of the verified launch (`invocation_for`, `invocation_with_model`) and adds the bundle on the harness's channel (`skill_channel`):
   - Claude Code: `--append-system-prompt <bundle>`.
   - Codex CLI: `-c developer_instructions=<bundle>`, encoded as a TOML basic string so the text cannot become another key.
   - OpenCode, Gemini CLI, Pi, and Goose: the bundle is placed before the request in the prompt (argument for OpenCode, stdin for the others).
4. An empty bundle produces exactly the previous launch.

Skills are static, non-secret text, so they may travel as arguments. They never contain credentials, connection details, or row data, and `Debug` output of bundles and invocations prints names and sizes only.

## Verification

- `cargo test -p ds-agent --test skills`: catalogue matches the folders on disk, spec and house rules, selection for every engine, environment, task, and trigger language, the exact channel and single occurrence for each harness, unchanged launches with an empty bundle, and no secret-shaped values (checked with `ds_diagnostics::redact` and a DSN pattern) in any skill, prompt, or launch.
- `cargo test -p ds-agent --test process`: stub executables for Claude Code, Pi, Codex CLI, Gemini CLI, Goose, and OpenCode exit with an error unless the skills arrive on the expected channel and the prompt is otherwise unchanged.
- `cargo test -p ds-agent --test live_agents live_skills -- --ignored --nocapture`: sends a canary skill to every installed, signed-in agent and checks the marker comes back. Limit it with `LIVE_SKILL_AGENTS="Claude Code,Pi"`. On 29/11/2026 it passed for Claude Code, Codex CLI, OpenCode, and Pi; Gemini CLI was not signed in on the verification machine and Goose was not installed, so those two are covered by the stub tests only.

## Follow-ups

- Show the skills applied to a turn in the Context panel (deferred until the Aurora restyle lands).
- Harness hardening found during research, outside this change: OpenCode `run` should use `--standalone` so it does not reuse the shared background server, and has no tool restriction today; Claude Code could add `--strict-mcp-config`; Codex could set `features.shell_tool=false`.
- Gemini CLI reported "Approval mode overridden to \"default\" because the current folder is not trusted" in the live run, so `--approval-mode plan` may not hold in the agent sandbox. This predates the skills change and belongs with the hardening follow-up.
