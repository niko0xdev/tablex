# Agent launch hardening

Database Studio runs each agent CLI so that it sees the app's prompt and nothing else: no tools, no MCP servers, and none of the user's own instructions, skills, plugins, or hooks. This page records how each harness is launched, what was measured on 29/11/2026, and what still depends on the harness.

The launches live in `invocation_for` (`crates/agent/src/run.rs`). Every run also has a cleared, allowlisted environment, an empty `0700` sandbox folder as its working directory, a timeout, and capped output, as described in ADR-014.

## Launches

| Harness | Launch (besides the prompt, model, and skills) | What it stops |
|---|---|---|
| Claude Code | `-p --output-format text --no-session-persistence --tools "" --strict-mcp-config`, with `CLAUDE_CODE_SAFE_MODE=1` | `--tools ""` removes every tool. `--strict-mcp-config` with no `--mcp-config` loads no MCP servers. Safe mode skips `CLAUDE.md` memory, skills, plugins, hooks, and custom agents, while sign-in and model selection work as usual. The variable is what `--safe-mode` sets, and older versions without safe mode ignore it instead of failing on an unknown flag. |
| Codex CLI | `exec --skip-git-repo-check --ephemeral --ignore-user-config --ignore-rules -s read-only`, `-c features.<name>=false` for each name in `CODEX_DISABLED_FEATURES`, `-c web_search="disabled"`, `-c project_doc_max_bytes=0`, `-c skills.include_instructions=false` | The user's `config.toml` (and the MCP servers it declares) and execution-policy rules are not loaded. Shell, unified exec, apps (connectors), plugins, hooks, browser and computer use, image tools, goals, tool suggestions, and sub-agents are switched off, and the code-mode host is off so the remaining `exec` wrapper fails closed. Project `AGENTS.md` and the skills list are left out. `-c features.<name>=false` is used rather than `--disable` because Codex ignores unknown names in `-c` but rejects them in `--disable`, so the list survives feature renames. |
| OpenCode | `run --standalone --archived --agent database-studio`, with `OPENCODE_CONFIG_CONTENT` defining that agent, and `OPENCODE_DISABLE_PROJECT_CONFIG=1`, `OPENCODE_DISABLE_CLAUDE_CODE=1`, `OPENCODE_DISABLE_AUTOUPDATE=1` | `--standalone` runs a private server instead of the shared background service that "owns sessions, configuration, integrations, permissions, and tool execution" ([CLI](https://opencode.ai/docs/cli/)). The `database-studio` agent appends deny rules for every action after OpenCode's defaults; the last matching rule wins, so tools are hidden and every call is refused ([permissions](https://opencode.ai/docs/permissions/)). Project configuration and Claude Code compatibility files (`CLAUDE.md`, `.claude/skills`) are not read. |
| Gemini CLI | `--skip-trust --approval-mode plan --admin-policy <sandbox>/database-studio-deny-all.toml -e none -o text -p <instruction>` | Without `--skip-trust`, an untrusted folder makes Gemini CLI print "Approval mode overridden to "default" because the current folder is not trusted", so plan mode never applied. The sandbox is the app's own empty folder, so trusting it for one run is safe. The policy denies every tool (`toolName = "*"`, `decision = "deny"`) at the admin tier, so no user, workspace, or extension rule can re-allow one; plan mode alone still allows read-only tools such as web fetch ([policy engine](https://github.com/google-gemini/gemini-cli/blob/main/docs/reference/policy-engine.md)). `-e none` loads no extensions. |
| Pi | Unchanged: `-p --mode text --no-session --no-tools --no-extensions --no-skills --no-prompt-templates --no-context-files --no-mcp --no-approve --offline` | Already isolated. |
| Goose | Unchanged: `run --no-session --quiet --output-format text --instructions -`, with `GOOSE_MODE=approve` | Any tool call waits for an approval that never comes, because stdin is closed. |

The Gemini CLI policy is the only file Database Studio writes for an agent. It is fixed text, written fresh inside the sandbox before each run with `0600` permissions after removing whatever was at that path (so a planted link cannot redirect it), and `AgentInvocation::support_files` refuses any path that is not directly inside the sandbox.

## Measured on 29/11/2026

Versions: Claude Code 2.1.296, Codex CLI 0.167.0, OpenCode 2.4.1, Gemini CLI 0.41.2, Pi 1.5.0. Goose is not installed on the verification machine.

| Harness | Before | After |
|---|---|---|
| Claude Code | Asked whether it had user memory or `CLAUDE.md` instructions, it answered with the user's required reply language, so `~/.claude/CLAUDE.md` reached every run. | Same question answered "NO" with `CLAUDE_CODE_SAFE_MODE=1` and with `--safe-mode`. |
| Codex CLI | `codex debug prompt-input` showed the user's global skills list (about 40,000 characters), connector and MCP tool namespaces from the user's configuration, and plugin suggestions. Asked to list its tools under the old launch, it named hundreds, including GitHub merge and file-write tools, site deployment tools, and a Node REPL. | The same question under the new launch named only Codex's built-in wrapper and collaboration functions; the code-mode wrapper fails closed ("code-mode host is disabled"). |
| OpenCode | `opencode debug agents` showed the default `build` agent allowing every action, and the old launch listed `read, write, edit, glob, grep, shell, webfetch, websearch, question, subagent, skill, generate_image, generate_video, execute`. | The new launch listed only `skill`, and asked to use it, the agent reported the call was refused for lack of permission. |
| Gemini CLI | "Approval mode overridden to "default" because the current folder is not trusted" on every run. | No override message with `--skip-trust`. Gemini CLI parsed and accepted the deny-all policy at the admin tier, and reported schema and TOML errors for broken policy files, so the file is really loaded. Gemini CLI is not signed in on the verification machine, so a model run was not possible. |

## What still depends on the harness

- **Codex CLI global instructions.** `~/.codex/AGENTS.md` is still loaded: Codex has no switch for it short of a different `CODEX_HOME`, which would also move the sign-in. The skills travel as developer instructions, which rank above it. Codex's collaboration functions are still offered; any sub-agent inherits the same read-only launch.
- **Codex CLI user configuration.** `--ignore-user-config` also ignores a model or provider chosen in `config.toml`. Choose the model in Settings › AI & agents instead; a provider other than the signed-in account is not supported for Codex runs.
- **OpenCode MCP servers.** A private server still starts the MCP servers in the user's global OpenCode configuration (there is no switch to turn them all off), but the agent's rules hide and deny their tools.
- **Gemini CLI global context.** `~/.gemini/GEMINI.md` may still be loaded; Gemini CLI has no command-line switch for it.
- **Unknown flags.** Codex `--ignore-user-config` and `--ignore-rules`, OpenCode `--standalone`, and Gemini CLI `--skip-trust` and `--admin-policy` are required. A much older CLI that lacks one fails the run with its own error, which the app shows with the sign-in hint, rather than running unprotected.

## Verification

- `cargo test -p ds-agent --lib`: exact launch arguments, environment, and support files for each harness, the OpenCode agent JSON, and the Gemini CLI policy text.
- `cargo test -p ds-agent --test hardening`: stub executables for Claude Code, Codex CLI, OpenCode, and Gemini CLI exit with an error unless every switch and variable arrives on the real process; the Gemini CLI policy is on disk with `0600` permissions, a planted link is replaced without touching its target, and support files outside the sandbox are refused.
- `cargo test -p ds-agent --test skills`: no secret-shaped value in any argument, prompt, variable, or support file, and only the expected variables are set.
- `cargo test -p ds-agent --test live_agents -- --ignored --nocapture`: real plans and the skills canary through every installed, signed-in agent with the hardened launches.
