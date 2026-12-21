# TableX — Milestone & Acceptance Ledger

Verified on **2026-11-27** on Apple Silicon (`arm64`, Apple M1 Pro, 16 GiB RAM, macOS 26.5.1, `rustc 1.100.0`).

## Milestone Status

| Milestone | Scope | Status | Concrete Evidence |
|---|---|---|---|
| M0 Research/PoC | Toolchain, crate/license matrix, Astryx pin (`00417ea53de4`), GPUI Kit (`0.11.0`) compile & bundle size baseline, ADRs | Done | `docs/reference-matrix/m0-matrix.md`, `docs/adr/README.md`, 34 MB `.app` / 11 MB `.dmg` measured |
| M1 Foundation | 13-crate workspace, zero-leak `ds-domain`, `ds-diagnostics` redaction & rotating logs, macOS Keychain `ds-credential-store`, SQLite `ds-local-storage` migrations & `0600` perms, `ds-design-system` Astryx Native + dev-only `ds-design-gallery` | Done | `cargo test --workspace` (WCAG AA contrast, Keychain/memory lifecycle, redaction, SQLite migrations) |
| M2 DB Core | Bundled SQLite, PostgreSQL (`tokio-postgres-rustls` strict TLS + original SNI), MySQL/MariaDB (`mysql_async` + TLS), Direct/SSH/SOCKS5/Kubernetes/Cloud transports, dialect quoting & SQL splitting | Done (Live Verified) | Unit + live integration passed against bundled SQLite, Kiri `postgres:16-alpine` (`127.0.0.1:15432`), and Kiri `mysql:8.4` (`127.0.0.1:13306`) |
| M3 Workspace | Explorer, virtualized grid, server-side pagination, staged pending edits with NULL-safe optimistic concurrency rollback, Tree-sitter SQL editor, streaming query runner + cancel, query history, streaming CSV/JSON export & transactional CSV import | Done | `crates/engine/tests/e2e_acceptance.rs` (20k-row streaming export, preview cap, conflict rollback, prod RO block) |
| M4 Cloud | AWS (SSO/STS, RDS/SSM discovery, SSM port-forward, RDS IAM signing), GCP (gcloud vs ADC, Cloud SQL Auth Proxy v2, IAP+SSH), Azure (Entra `ossrdbms-aad`, Flexible Server discovery, Bastion+SSH), 7-stage diagnostics & helper supervisor | Implemented (local helper detection verified; live cloud accounts pending credentials) | `--self-check` verified `ssh`, `aws`, `session-manager-plugin`, `gcloud`, `az` on host; live cloud tests require scoped test accounts |
| M5 Hardening & Packaging | `fmt`, `clippy -D warnings`, `test --workspace`, macOS ARM64 `.app` & compressed `.dmg`, `design-gallery` excluded from bundle, runbooks, CI workflow | Done (ad-hoc signed; Developer ID notarization ready via env vars) | `packaging/macos/build_dmg.sh`, `.github/workflows/ci.yml`, `docs/runbooks/README.md` |

## Verification Commands & Measured Results (2026-11-27)

1. **Formatting**: `cargo fmt --all -- --check` → **PASS** (exit 0)
2. **Linting**: `cargo clippy --workspace --all-targets -- -D warnings` → **PASS** (exit 0, 0 warnings across all 13 crates)
3. **Unit, E2E & Live Kiri DB Tests**: `LIVE_PG_PORT=15432 LIVE_MYSQL_PORT=13306 cargo test --workspace` → **PASS** (19/19 tests passed, 0 failed):
   - Includes `crates/engine/tests/live_pg_mysql.rs` (2/2 passed in 0.17s against Kiri `postgres:16-alpine` & `mysql:8.4`: lossless `Decimal`/`Uuid`/`Json`/`UInt`/`Bytea`, introspection, optimistic concurrency updates, streaming CSV export, and server-enforced read-only `DELETE` blocking).
   - Real bugs caught & fixed during Kiri live testing: MySQL text-protocol typed integer/unsigned/float/temporal decoding, and `MysqlSession::close()` returning checked-out `Conn` before `pool.disconnect()`.
   - `ds-credential-store`: 1 passed (`memory_secret_store_lifecycle_and_redaction`)
   - `ds-db-core`: 4 passed (dollar-quote splitting, Unicode/injection quoting, NULL-safe optimistic concurrency SQL, destructive SQL detection)
   - `ds-db-drivers`: 1 passed (SQLite full lifecycle, introspection, concurrent streaming backpressure, enforced read-only authorizer)
   - `ds-design-system`: 1 passed (WCAG 2.1 AA contrast ratios >= 4.5:1 across Light/Dark semantic tokens)
   - `ds-diagnostics`: 2 passed (DSN/JWT/AWS key/Bearer/PEM redaction)
   - `ds-engine` unit: 2 passed (optimistic concurrency conflict rollback, CSV formula-injection guard + NDJSON + transactional CSV import)
   - `ds-engine` E2E (`tests/e2e_acceptance.rs`): 3 passed (`AC01/02` no secrets in SQLite, `AC03/08/09/10` 20k-row streaming export + preview cap + prod enforced read-only + prod history privacy + staged diagnostics, `AC11` strict TLS custom CA failure + secret redaction)
   - `ds-local-storage`: 1 passed (profiles, history, drafts, settings, SSH known_hosts roundtrip)
   - `ds-transport`: 2 passed (strict `rustls` VerifyFull config, missing custom CA fail-closed)
4. **Release Packaging & Bundle Audit**: `./packaging/macos/build_dmg.sh` → **PASS**
   - Uncompressed `dist/TableX.app`: **34 MB** (ADR-012 note: +4 MB above initial 30 MB goal due to GPUI + bundled SQLite + Tree-sitter SQL + rustls; avoiding monolithic cloud SDKs prevented >40 MB bloat)
   - Compressed `dist/Database-Studio-arm64.dmg`: **11 MB** (`SHA-256: 7bdfe1cbc6b61e0bc3df9b06b7844cd7ee16b8a9ef8bbacfea5fba4c641f117c`)
   - Verified `dist/TableX.app/Contents/MacOS/design-gallery` does **not** exist.
5. **Release Binary Self-Check**: `"dist/TableX.app/Contents/MacOS/tablex" --self-check` → **PASS**
   - State DB created at `~/Library/Application Support/dev.tablex.app/state.sqlite3` (`0600`)
   - Detected helpers: `ssh` (OpenSSH 10.2p1), `aws` (2.34.29), `session-manager-plugin` (1.2.814.0), `gcloud` (575.0.0), `az` (2.81.0); honestly reported `cloud-sql-proxy` and `kubectl` missing.

## AI-first Redesign on Astryx Neutral (28/11/2026)

Branch `feat/ai-first-astryx-ui`. Scope: ADR-014 (local agent CLI integration) and ADR-015 (AI-first IA on Astryx Neutral); specification in `design/DESIGN_SPEC.md` v2.0.

| Area | Status | Evidence |
|---|---|---|
| `ds-agent` crate (detection, schema-only prompts, sandboxed non-interactive runs, plan parsing, read/write classification, Plan/Act/production policy) | Done | 38 unit and process tests (67-case SQL classification table, stub agents for stdin/argument/output-file runs, timeout, cleared environment, `0700` sandbox) |
| Live agent → engine flow on real SQLite | Done for Claude Code, Codex CLI, OpenCode; Gemini CLI not signed in on this host | `cargo test -p ds-engine --test live_agent_e2e -- --ignored --nocapture` (and `DS_LIVE_AGENT=codex|opencode|gemini`): each agent planned from the schema only (the prompt is asserted to contain no row values), TableX executed the approved read, and the results matched the seeded data (London 300, Manchester 150, Bristol 40; the refunded order excluded). Gemini CLI 0.41.2 exited 41 with "Please set an Auth method", which the app surfaces as a sign-in remediation rather than a fabricated answer. |
| Astryx Neutral tokens, Light and Dark | Done | `ds-design-system` contrast tests cover every text pair and the SQL syntax palette in both modes; they caught dark muted text at 4.46:1 on popovers, fixed to `#9A9A9A` |
| AI-first shell: Ask home, threads, plan step cards, Review change dialog, `⌘K` search-or-ask, sidebar, toasts | Done | Offscreen renders below; `ds-desktop-ui` unit tests for agent resolution, thread review/busy state, thread titles, connection-string parsing, and diagnostics question privacy |
| Data & SQL canvases, Connections, connection dialog, connection check, Activity, Settings › AI & agents | Done | Offscreen renders below |
| Visual QA | Done (offscreen) | `cargo run -p ds-desktop-ui --features preview --example previews -- <dir>` renders 20 scenarios with GPUI's headless Metal renderer (light, dark, 900 × 600). Selected renders are committed under `design/previews/`. Two defects were found this way and fixed (inline result preview collapsing; `SF Mono` not installed system-wide, now `Menlo`). |

Commands and results on this host (Apple Silicon, macOS, `rustc 1.100.0`):

1. `cargo fmt --all -- --check` → **PASS**
2. `cargo clippy --workspace --all-targets -- -D warnings` → **PASS**; `cargo clippy -p ds-desktop-ui --features preview --all-targets -- -D warnings` → **PASS**
3. `cargo test --workspace` → **PASS** (88 passed, 0 failed, 2 ignored live tests)
4. Live agent flow → **PASS** for Claude Code 2.1.296, Codex CLI 0.167.0, OpenCode 2.4.1 (see table)
5. `cargo build --release -p tablex` → **PASS**; stripped binary **36 MB** (the bundle budget in ADR-012 should be re-measured with `packaging/macos/build_dmg.sh`); `tablex --self-check` → **PASS**

Known limitations and follow-ups:

- Threads live for the session only. They are not persisted, because plans contain SQL text and production history policy (ADR-009) omits SQL; persistence needs a redaction design first.
- Interactive GUI QA in a visible window (VoiceOver, IME, pointer flows) is still manual (AC12); screen capture of a live window was unavailable on this host without Screen Recording permission, so visual checks used the offscreen renderer.
- Grid edits are refused in `ops.rs` (not only disabled in the UI) for read-only profiles and for production when `strict_prod_readonly` is on; the connection dialog also locks read-only on for production.
- Deleting a saved connection now removes the Keychain items it owns (database password and any SSH or SOCKS5 secrets) through `ds_credential_store::delete_profile_secrets`; if Keychain removal fails, the connection is kept and the error is shown (`cargo test -p ds-credential-store`, `cargo test -p ds-engine --test e2e_acceptance`).

### Canvas v2 parity (28/11/2026)

The design canvas was redrawn for every page and dialog in light and dark; the gaps it showed were then implemented on this branch.

| Area | What changed | Evidence |
|---|---|---|
| Stoppable planning, agent fallback | Planning shows the real table count and a Stop button that kills the agent's whole process group; a stopped turn reads "Stopped – nothing ran". An agent error offers "Use <other ready agent> instead". | `ds-agent` process tests (child processes killed, a cancelled handle never starts the agent) |
| Review change | Facts row (kind, estimated rows, undo or policy). Row estimates come only from PostgreSQL `EXPLAIN (FORMAT JSON)` on a single data-changing statement and never run the write; other engines show "Not estimated". Destructive writes need the table name typed. Writes run in one transaction where the engine allows it, every statement of a step runs, and "rolled back" is shown only after a successful rollback. | `ds-agent` review tests; renders 16–20 |
| Inline "Fix with agent" | The suggestion appears under the editor error as an explanation and a line diff; "Apply to editor" replaces the text only and refuses if the text changed meanwhile. | Render 27 |
| `⌘K` palette | Tables and Saved SQL groups, keyboard selection, `⌘↵` asks in Act mode (production stays in Plan). | Render 28 |
| Agent sign-in detection | Ready, Not installed, Not signed in, or Unknown sign-in, from local, non-secret checks only (Gemini CLI settings and environment, Codex CLI `auth.json` existence); Claude Code and OpenCode stay Ready as before. | `ds-agent` detection tests with temporary folders |
| Activity | History records who ran each query (you or a named agent) and whether it read or wrote (schema version 2, older rows load with both unknown). Filters: All, Reads, Writes, Agent, Failed, Production. | `ds-local-storage` migration test; render 41 |
| Connections | Connecting shows the real stage ("Opening SSH tunnel… 1 of 3"); an expired cloud sign-in shows the exact CLI command; deleting a connection removes its Keychain items. | Renders 43, 44, 48 |
| Cloud picker dialog, Structure, pending changes | "Find a database in the cloud" is a dialog; Structure offers question chips and warns that MySQL commits DDL immediately (the editor asks for confirmation too); the pending-changes drawer says ⌘S never commits. | Renders 45–50 |

Gates after merging both branches: `cargo fmt --all -- --check`, both `cargo clippy … -D warnings` runs, and `cargo test --workspace` → **PASS** (134 passed, 0 failed, 2 ignored live tests). The preview example renders 49 scenarios.

Not done, by design or for want of engine support: "Sign in again" shows and copies the CLI command rather than running it; there is no Cancel while connecting (the orchestrator has no safe cancel); multi-hop routes report as one stage; the write transaction and its Cancel use the connection's shared session, so a query started in another tab at the same moment joins it (the same limit as grid edits).

### Design parity check (28/11/2026)

Every v2 canvas artboard and state was rendered locally (a small static renderer for the `.dc.html` files in headless Chrome) and compared side by side with the app's offscreen render of the same state, in light and dark. 68 pairs were brought to match in layout, spacing, radii, colours, type, icons, and copy, including the shared chrome (filled New thread button, white ⌘K pill, 44 pt title bar), Ask home and threads (syntax-coloured step SQL, right-aligned numeric results, compact follow-up composer), the Review change dialog, `⌘K`, the SQL editor, Data & SQL, Structure, Connections, Activity, Settings, and the connection, connection check, and cloud dialogs. A new `ds_design_system::syntax` module colours read-only SQL with the Astryx syntax palette.

Intentional differences: real data replaces the canvas samples (for example "PostgreSQL" instead of "PostgreSQL 16", schema-derived suggestions, true row counts), and copy stays truthful where the canvas implied behaviour the engine does not have (no streamed row counts while running, no line number on errors that carry none, "Nothing runs from here" on blocked reviews).

Gates after merging: `cargo fmt --all -- --check`, both `cargo clippy … -D warnings` runs, and `cargo test --workspace` → **PASS** (147 passed, 0 failed, 2 ignored live tests). The preview example renders 76 scenarios.

### Connection rail, chats per connection, Context panel (28/11/2026)

| Area | What changed | Evidence |
|---|---|---|
| Connection rail | A Slack / Lens style rail lists every saved connection as its engine tile (selection bar and ring, connected dot, tooltip with name, environment, engine, and state), then Add connection and the app menus (Chats, Data & SQL, Connections, Activity, Settings). | Renders 02, 04, 31 |
| Chat sidebar | Appears on the Chats page only, with no collapse control; every other page uses the full width. Shows the connection selected in the rail: its name, environment, and status with Connect, New chat, and only that connection's chats, newest first. Choosing a connection opens its latest chat. | Renders 02, 04, 10, 31 |
| Model per agent | Settings › AI & agents has a Model field for each agent (empty means the agent's default), saved with the other settings in the local SQLite store (`app_settings`). Names are checked (letters, digits, `._:/@+-[]`, at most 128 characters, never a leading dash) and passed with the agent's own flag (`--model`, or `-m` for Codex CLI). Each chat records the model of its latest run and shows it in its header and Context panel. | `ds-domain` and `ds-agent` tests; render 12 |
| Chat scrolling | The chat scrolls to the newest message when a question is asked or another chat opens, and follows plans, results, and summaries while the reader is within 96 pt of the bottom. | Render 04 |
| Context panel | Connection (target, status, read-only), agent and mode, tables the chat's queries touch, the schema size the agent planned from, and each query with its state; a query opens in the SQL editor, and Expand opens all of them as one script. Hidden below 1,180 pt or on request. | Renders 04, 22 |
| Lucide icons | Environment badges, step and history statuses, diagnostic stages, the `⌘K` palette, and the production pill use Lucide icons with their text instead of text symbols. | Renders 04, 11, 77 |
| Pi and Goose | Pi runs in print mode with no tools, extensions, skills, MCP, context files, or saved session; Goose runs `run --no-session --quiet --instructions -` with `GOOSE_MODE=approve`, so no tool runs unattended. Sign-in: Pi `auth.json` existence or a provider key variable; Goose `GOOSE_PROVIDER` in its environment or `config.yaml`. | `ds-agent` invocation and detection tests |

### Built-in agent skills (29/11/2026)

| Area | What changed | Evidence |
|---|---|---|
| Embedded `SKILL.md` catalogue | Added 13 portable Agent Skills (`crates/agent/skills/<name>/SKILL.md`), compiled in via `include_str!` (`crates/agent/src/skills.rs`) and documented in `docs/agent-skills.md`. Deterministic selection (`select_skills` / `SkillBundle`) by task (`plan`, `fix`, `editor-fix`, `summary`), engine dialect, write policy (`writes_blocked`), and English/Vietnamese trigger words. | `cargo test -p ds-agent --test skills` (14 passed) |
| Harness skill channels | `invocation_with_skills` injects rendered `<skills>` via `--append-system-prompt` for Claude Code, `-c developer_instructions=...` (TOML basic string) for Codex CLI, and `PromptPreamble` for OpenCode, Gemini CLI, Pi, and Goose (verified via `pi --mode json` that Pi 1.5.0 leaves `system.content` empty for `--append-system-prompt`/`--system-prompt`). Wired into `crates/desktop-ui/src/shell/agent_ops.rs`. | `cargo test -p ds-agent --test process` (16 passed); `cargo test -p ds-agent --test live_agents live_skills -- --ignored --nocapture` passed for Claude Code, Codex CLI, OpenCode, and Pi, each returning the canary word only the injected skill contains (Gemini CLI not signed in on this machine; Goose not installed) |

Gates on 29/11/2026: `cargo fmt --all -- --check` → PASS; `cargo clippy --workspace --all-targets --all-features -- -D warnings` → PASS; `cargo test --workspace` → PASS (176 passed, 0 failed, live tests ignored by default).

### Agent launch hardening (29/11/2026)

| Area | What changed | Evidence |
|---|---|---|
| Claude Code | Adds `--strict-mcp-config` and `CLAUDE_CODE_SAFE_MODE=1`: no MCP servers, and no `CLAUDE.md` memory, skills, plugins, or hooks from the user's setup. | `ds-agent` unit and `hardening` tests; live: the user-memory question answered "NO" (it named the user's reply language before) |
| Codex CLI | Adds `--ignore-user-config`, `--ignore-rules`, `-c features.<name>=false` for shell, exec, code mode, apps, plugins, hooks, browser, computer use, image tools, goals, tool suggestions, and sub-agents, web search off, no project docs, and no skills list. | `ds-agent` unit and `hardening` tests; live: the tool list fell from hundreds (GitHub, deployment, Node REPL) to Codex's built-in wrapper and collaboration functions |
| OpenCode | Runs `--standalone` with a `tablex` agent from `OPENCODE_CONFIG_CONTENT` that denies every action, and skips project config and Claude Code files. | `ds-agent` unit, `process`, and `hardening` tests; live: tools fell from `read, write, edit, shell, execute` and more to `skill`, whose calls are refused |
| Gemini CLI | Adds `--skip-trust` (plan mode was silently dropped in the untrusted sandbox), `-e none`, and a deny-all policy at the admin tier, written fresh into the sandbox (`0600`) before each run. | `ds-agent` unit and `hardening` tests (policy on disk, planted link replaced, paths outside the sandbox refused); live: no override message and the policy is parsed (Gemini CLI not signed in, so no model run) |
| Docs | `docs/agent-launch-hardening.md` (launches, measurements, residual risks); ADR-014 amended. | Docs review |

Live: `cargo test -p ds-agent --test live_agents -- --ignored --nocapture` passed, with a real plan from Claude Code and the skills canary from Claude Code, Codex CLI, OpenCode, and Pi under the hardened launches.

Gates on 29/11/2026: `cargo fmt --all -- --check` → PASS; `cargo clippy --workspace --all-targets --all-features -- -D warnings` → PASS; `cargo test --workspace` → PASS (184 passed, 0 failed, live tests ignored by default).

### Aurora design system (29/11/2026)

| Area | What changed | Evidence |
|---|---|---|
| Palette | `AstryxTokens` now carries the Aurora values: warm paper `page` / `surf` / `soft` / `act` neutrals, a violet accent (`#6D28D9` light, `#A78BFA` dark) for primary actions and focus, Aurora status tints, and warm shadows. New `active` and `on_ink` roles; dark popovers equal `surface` so `soft` tracks stay visible in dialogs. | `ds-design-system` WCAG AA tests for every text pair in both modes |
| Pastel tiles | `Tint` (lilac, peach, sky, butter, rose, mint, ink) with `tint_tile`; engine marks moved onto them (PostgreSQL sky, MySQL butter, MariaDB peach, SQLite mint). | Tile and engine contrast tests; renders 02, 10 |
| Typefaces | Plus Jakarta Sans (UI) and IBM Plex Mono (code) embedded from their upstream repositories under SIL OFL 1.1, registered at start-up and in previews, and set as the gpui-component default families. | `fonts` test; `assets/fonts/README.md` |
| Shapes | Pill buttons (`button_colours` shared with `page_button` and `action_button`, new Line and Tint tones), `soft` chips that turn ink when selected, pill segmented tracks, round icon buttons, a 34 pt `nav_row` primitive (the chrome does not use it yet), Aurora status pills, and a one-line composer whose hint ellipsises first, then the connection name and agent label, so the environment pill and send button stay whole inside it at the minimum window width (preview `32-narrow-production-long-name`); the production banner wraps instead of overflowing. Irreversible confirms (Purge history, Delete connection) use a `DangerSolid` tone whose hover deepens the red instead of turning violet. | Renders 02, 04, 09, 13, 21 |
| Switches | Off tracks use a `switch_off` token (`#8C877D` light, `#46433D` dark) and the on knob uses `on_accent`, so knob and track are at least 3:1 apart in both themes (WCAG 1.4.11, pinned by `switch_knob_and_track_meet_non_text_contrast`). | Token tests |
| Spec | `design/DESIGN_SPEC.md` 3.0 documents the Aurora tokens, tiles, type, shapes, and components; `design/previews` re-rendered. | – |

Gates: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, and `cargo test --workspace` → **PASS**. The preview example renders 76 scenarios.

### Record trace (Phase 1) (29/11/2026)

Branch `feat/db-investigation-phase1`.

| Area | What changed | Evidence |
|---|---|---|
| `ds-investigate` crate | Pure planning/formatting logic for Record trace (`lookup`, `relations`, `trace`, `timeline`, `evidence`, `sql`): parses ticket probes, ranks indexed/key lookup candidates (indexed-only on Production), plans bounded parameterised `SELECT`s, walks parent/child foreign keys with cycle reuse and a depth limit, orders timestamps chronologically, and renders secret-redacted Markdown evidence. | `cargo test -p ds-investigate` (38 unit tests and 1 SQLite integration test passed, 0 failed) |
| Engine and drivers | Server-side statement timeouts in the PostgreSQL and MySQL/MariaDB drivers, and `QueryService::execute_read` for single-statement parameterised read-only execution recorded in Activity under `QuerySource::Trace`. | `ds-db-drivers` and `ds-engine` unit tests |
| Desktop UI | Wired `AppRoute::Trace`, connection rail item (`Record trace`), `⌘K` palette entry, Activity `QuerySource::Trace` chip, and `crates/desktop-ui/src/shell/trace.rs` (lookup search, candidate matches, expandable trace tree, Timeline / Row details / Reads inspector, and Copy evidence Markdown). | Quality gates below |

Review fixes (29/11/2026):

| Finding | Fix | Evidence |
|---|---|---|
| PostgreSQL `SET statement_timeout` could interleave between concurrent statements on one session | `StatementTimeoutGate` holds a per-session lock from the `SET` until the statement has been sent and bound, and releases it before rows stream. | `timeout_set_and_statement_start_never_interleave`, `timeout_is_resent_in_transactions_and_after_failures` |
| A partial lookup was shown as "No matching rows found" | `LookupCoverage` counts candidate columns searched against the total, tables over the 200-table limit, tables that could not be described, schemas that could not be listed, and failed reads. The UI and evidence state the gaps ("Searched 40 of 132 candidate columns …") and only a complete search says nothing matched. | `partial_coverage_is_spelled_out`, `the_column_limit_is_reported_not_hidden`, evidence test |
| `character(n)` keys cast the column on PostgreSQL | Blank-padded columns bind `$1::text::bpchar`, so the column stays bare and its index usable. | `fixed_char_keys_stay_sargable_on_postgres`, `fixed_char_keys_are_candidates_and_cast_the_parameter` |
| Superseded lookups kept reading | `ReadCancel` stops a lookup when a new search starts, the trace is closed or replaced, the page is left, or the connection is disconnected. The server is asked to stop a read only once it has reported its columns, so the cancel cannot reach another statement queued ahead of it on the shared session. | `read_cancel_stops_a_running_read_on_the_server`, `an_already_cancelled_read_never_starts` |
| Key labels and displayed SQL showed secret key values | Key labels and parameter comments are redacted with the same rule as row values. | `secret_keys_are_redacted_in_labels_and_planned_sql`, `display_sql_redacts_values_bound_for_secret_columns` |
| Hard-coded 30 s trace timeout | Reads use the profile's query timeout, capped at 10 s on Production and 30 s elsewhere. | `production_limits_are_tighter_and_never_exceed_the_connection_timeout` |
| Untyped SQLite key columns never matched stored integers | An integer-looking key is compared as `col IN (?, ?)` with its integer and text forms; the index still serves it. | `child_rows_are_found_through_an_untyped_foreign_key` (in-memory SQLite) |
| A cancelled read could show partial rows as loaded | `execute_read` returns `Cancelled` with an error and no rows. | `a_cancel_event_is_reported_as_cancelled_not_loaded`, `refuses_multiple_statements_and_writes_without_running_them` |
| Lower severity | `bigint unsigned` keys above `i64::MAX` bind as unsigned on MySQL/MariaDB (with an accurate reason elsewhere); row identity uses a typed, escaped encoding so composite keys cannot collide; relation reads are refused after a reconnect until the schema is searched again. | `unsigned_bigints_above_i64_bind_on_mysql_with_honest_reasons_elsewhere`, `composite_identities_do_not_collide` |

Statement timeouts are user-visible and differ by engine. Statements are bounded on the server as well as in the app: editor queries and agent steps by the profile's query timeout, and Record trace reads by its shorter cap:

- PostgreSQL: `statement_timeout` stops any statement, reads and writes alike. Behind a transaction-pooling proxy such as PgBouncer the session setting can reach another client's statement or be lost between statements; the app's own timeout and cancel still apply.
- MySQL: `max_execution_time` stops read-only `SELECT`s only; writes and DDL are bounded by the app's timeout and `KILL QUERY`.
- MariaDB: `max_statement_time` stops every statement, including writes and DDL, so a long migration or bulk update run from the editor stops at the profile's query timeout. Raise the profile's query timeout before running one.

Gates on `feat/db-investigation-phase1` after the review fixes:

1. `cargo fmt --all -- --check` → **PASS** (exit 0)
2. `cargo clippy --workspace --all-targets --all-features -- -D warnings` → **PASS** (exit 0)
3. `cargo test --workspace` → **PASS** (203 passed, 0 failed, 2 ignored live tests)

Not verified here: the PostgreSQL ordering guarantee against a live server (no `LIVE_PG_PORT` database was available; the ordering is proven by a unit test on the gate), and the UI states by hand in the running app.

## Remaining External / Environment-Dependent Gates

- **AC04 / AC05 / AC06 live cloud tests**: Require dedicated least-privilege AWS, GCP, and Azure test environments (no production credentials were used or fabricated).
- **AC12 interactive macOS GUI QA**: Manual VoiceOver traversal, Vietnamese/CJK IME composition, and visual screenshot baseline approval on macOS desktop.
- **AC13 Developer ID signing & Apple notarization**: Scripted in `packaging/macos/build_dmg.sh`; requires setting `DEVELOPER_ID_APP` and `NOTARY_KEYCHAIN_PROFILE` in release CI.

## TableX rename (29/11/2026)

The app is renamed from Database Studio to TableX for 0.1.1: app and menu names, `TableX.app` with the `tablex` binary and crate, bundle identifier `dev.tablex.app`, Keychain service `dev.tablex.app`, the OpenCode agent `tablex`, the Gemini CLI policy file `tablex-deny-all.toml`, the Postgres `application_name`, and the DMG `TableX-<version>-arm64.dmg`. Internal `ds-*` crate names are unchanged.

| Area | What changed | Evidence |
|---|---|---|
| App data | Import a consistent snapshot of the legacy SQLite database, then publish the completed snapshot in the new directory. The old database stays in place. | `cargo test --locked -p ds-local-storage -p ds-credential-store` passed, including a snapshot with an open legacy WAL connection and a second launch. |
| Keychain | Create the new item only if absent. If a concurrent save wins, use the current item. A failed copy leaves the legacy item available. | Same command passed, including a regression test for a save during migration. |
| Logs | New logs go to `~/Library/Logs/dev.tablex.app`; the old `dev.databasestudio.app` log folder is left in place. | Docs |

Release candidate verification on 29/11/2026, macOS ARM64:

- `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings` passed.
- `cargo test --workspace --locked` passed with 245 tests, no failures, and four ignored. `cargo test --locked -p ds-credential-store live_keychain -- --ignored` passed against the macOS Keychain with disposable items.
- `./packaging/macos/build_dmg.sh` produced the ARM64 DMG. The mounted bundle passed `codesign --verify --deep --strict` and contained the Applications shortcut and no design gallery. Its SHA-256 checksum and `hdiutil verify` passed.
- A fixture written into the state database created by the published 0.1.0 binary was visible to the mounted 0.1.1 binary via `--self-check`. The import preserved the legacy database with an open WAL connection. A second launch preserved the imported profile, and SQLite reported the new database passed `PRAGMA integrity_check`.
- GitHub Actions could not start the macOS job because of the account's payment or spending limit. The results above were obtained locally.

## TableX macOS brand mark (29/11/2026)

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace --locked` passed on macOS ARM64.
- The GPUI preview harness rendered the About card in Light and Dark. The mark, TableX™ wordmark, and version were visible in both captures.
- `./packaging/macos/build_dmg.sh` produced an ARM64 DMG. The checksum, `hdiutil verify`, and strict code-signature checks passed. The bundle declared `TableX.icns`, from which `iconutil` extracted the 16 px and 1024 px representations.
- From the mounted DMG, `tablex --self-check` completed with a temporary user directory. The native **TableX → About TableX** menu opened the branded About card from a fresh launch, verified from the running app's window.
- GitHub Actions could not allocate a runner because of the account's payment or spending limit.

## TableX 0.1.2 preview (29/11/2026)

- `cargo fmt --all -- --check`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, and `cargo test --workspace --locked` passed on macOS ARM64. The workspace suite reported 245 passed, no failures, and four ignored.
- `./packaging/macos/build_dmg.sh` built the ARM64 0.1.2 DMG (bundle build 3). The mounted image passed SHA-256, `hdiutil verify`, and strict signature checks. `iconutil` extracted both 16 px and 1024 px icon representations. The native About menu showed the logo, the TableX™ wordmark, and version 0.1.2.
- The mounted app imported a disposable fixture written into the actual 0.1.0 database schema. It preserved the legacy database with an open WAL connection, retained the imported profile on the second launch, and passed SQLite's integrity check.
- GitHub Actions could not start the job because of the account's payment or spending limit. The preview uses ad-hoc signing and has no Apple notarisation.

## TableX 0.1.3 MySQL TLS preview

- The fresh-process `mysql_tls_provider` regression test reproduced the Rustls provider panic on 0.1.2. It passed once mysql_async selected the ring provider used by the workspace. `cargo tree -i rustls -e features --locked` showed ring as the sole Rustls provider.
- `cargo fmt --all -- --check`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, and `cargo test --workspace --locked` passed on macOS ARM64. The workspace suite reported 246 passed, no failures, and four ignored.
- `cargo test --locked -p ds-engine --test live_pg_mysql live_mysql_full_workflow -- --nocapture` passed with `LIVE_MYSQL_PORT` and `LIVE_MYSQL_CA` pointing to a disposable MySQL 8.4 instance requiring TLS. The test covered connection, queries, metadata, and read-only enforcement.
- The mounted 0.1.3 DMG passed its SHA-256, image, signature, and self-check tests. A fresh launch with a disposable profile connected through the app's **Connect** button. MySQL reported the negotiated `TLS_AES_256_GCM_SHA384` cipher for that app session.
- GitHub Actions could not start the macOS job because of the account's payment or spending limit. The preview is ad-hoc signed and has no Apple notarisation.

## TableX 0.1.4 keyboard shortcuts

- The shell keeps keyboard focus available at start-up and restores it after focused controls are removed. The SQL editor handles Command–Return at the cursor and Command–Shift–Return for the full buffer. Command–S and the toolbar write the same local draft when draft storage is enabled. Closing a SQL tab reloads the remaining tab's draft into the editor.
- `cargo fmt --all -- --check`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, and `cargo test --workspace --locked` passed on macOS ARM64. The workspace suite reported 246 passed, no failures, and four ignored.
- `cargo test --locked -p ds-desktop-ui --features preview shortcut_tests` passed. It dispatches the actual key bindings at start-up, through the command palette, and in the SQL workspace. The start-up assertion failed on the original shell.
- `./packaging/macos/build_dmg.sh` built the ARM64 preview. The mounted candidate passed SHA-256, `hdiutil verify`, strict signature verification, and `--self-check`. Native keyboard events opened and dismissed the palette, navigated to Settings, opened and closed a SQL tab, persisted a draft, and ran the current and all statements against a disposable read-only SQLite profile. Query history recorded `select 42` for the statement under the cursor and both statements for Run all. The fixture data was unchanged.
- GitHub Actions did not allocate a runner because of the account's payment or spending limit. The macOS verification above ran locally.

## Open-source preview preparation (29/11/2026)

- Gitleaks scanned 75 commits in a Git mirror and reported one JWT in the diagnostics redaction test fixture. A separate scan of exported issue, pull request, comment, and release metadata found no matches. GitHub returned empty log archives and reported no stored workflow artefacts at the time of inspection.
- `actionlint`, `bash -n packaging/macos/build_dmg.sh`, the README link checks, and the README SQLite query passed. The SQLite fixture returned London 200 and Manchester 150.
- `cargo about generate --frozen --fail --target aarch64-apple-darwin` rendered the ARM64 dependency licences. A packaging smoke test reused the downloaded v0.1.4 ARM64 binary and verified the app signature, DMG checksum, bundled source and asset licences, and the error when notarisation is requested without a Developer ID.
- The v0.1.4 GitHub release download passed SHA-256 and image integrity verification. Gatekeeper rejected the disk image because it has no usable signature. The local signing check found no valid identity. Public download and E2E verification depend on creating and publishing a notarised candidate.
- On the v0.1.4 base, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, and `cargo test --workspace --locked` passed on macOS ARM64. The workspace suite reported 246 passed, no failures, and four ignored. The compiled live Agent test separately passed with `DS_LIVE_AGENT=codex` against disposable SQLite data, returning the expected totals after the approved read.
- `cargo audit --no-fetch` reported zero known vulnerabilities and nine unmaintained dependency warnings against the local RustSec database. The PR's hosted macOS job did not run any steps. GitHub reported recent account payment failures or the spending limit as the reason.

## Local agent documentation (29/11/2026)

- Diagram Design at `795eec4` passed `self_check.py` and `verify_geometry.py` for both standalone diagrams. The exported SVGs render inline in the documentation. Chrome displayed both HTML and SVG figures at 1,440 px and 390 px, with scrolling contained to the figure on mobile. The policy examples opened and closed by keyboard, and the HTML generated no external requests.
- Relative Markdown links, heading anchors, and image paths passed local checks. The guide distinguishes CLI execution on the Mac from provider inference, and documents the planning context and opt-in summary data against the current source.
- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, and `cargo test --workspace --locked` passed on macOS ARM64 (246 passed, no failures, and four ignored).

## Donation QR codes (29/11/2026)

- The supplied wallet addresses passed the EVM mixed-case checksum, Bitcoin mainnet Bech32, and Solana 32-byte Base58 format checks. ZXing-C++ decoded all four PNGs at native size and at the 144 px README display size. Each QR matched its printed address, with chain IDs 1 and 56 distinguishing Ethereum and BNB Smart Chain.
- The README links to the standalone sponsor page through an Aurora-coloured image button. The target, image paths, and all four QR payloads were checked again after moving the addresses to that page.

## Pre-launch production audit & E2E loop (02/12/2026)

- **Workspace hygiene**: Preserved uncommitted Kiri local dev-database fixtures (`scripts/`, `crates/engine/tests/live_pg_mysql.rs`, `docs/LEDGER.md`) on local branch `chore/kiri-dev-databases` (`625402e`) and fast-forwarded `main` to `origin/main` (`8ba1eef`). Pruned 6 clean merged worktrees; kept `/Volumes/ssd256/worktrees/codex/f194/tablex` untouched due to uncommitted `docs/LEDGER.md`.
- **Quality & security gates**: `cargo fmt --all -- --check` → **PASS**; `cargo clippy --workspace --locked --all-targets -- -D warnings` → **PASS**; `cargo clippy -p ds-desktop-ui --locked --features preview --all-targets -- -D warnings` → **PASS**; `cargo test --workspace --locked` → **PASS** (39 suites, 246 passed, 0 failed, 4 ignored live tests); `cargo test --locked -p ds-desktop-ui --features preview` → **PASS** (45 passed, including `shortcut_tests`). `cargo audit` against fetched RustSec DB (1,596 advisories, 941 dependencies) → **0 CVEs** (11 allowed warnings: 9 unmaintained, 2 yanked: `pin-project-lite 0.2.18`, `sha2 0.11.2`). `cargo-about 0.9.3` generated ARM64 dependency licences cleanly (`cargo about generate --locked --fail --target aarch64-apple-darwin`, 610 KB HTML).
- **Core SQL & live DB E2E**: Passed `ds-db-drivers::mysql_tls_provider` (1), `ds-transport` (2), `ds-engine::e2e_acceptance` (5), `ds-local-storage` (6), and `ds-credential-store` (10 unit + 1 live macOS Keychain test). Against local Kiri containers (PostgreSQL 16 on `15432`, MySQL 8.4 on `13306`, MariaDB 11 on `13307`), running `live_pg_mysql` after seeding exposed FK constraint `fk_items_order` on `DROP TABLE IF EXISTS orders`. Applied `SET FOREIGN_KEY_CHECKS = 0/1` fix on `main` (`d17fd55`), re-verified seeded PostgreSQL + MySQL (2 passed) and seeded MariaDB (1 passed), and re-passed the full workspace regression gate.
- **Agent CLI & Record trace E2E**: Passed `ds-agent` non-ignored tests (8 suites, 93 passed, 2 ignored), `ds-investigate` (38 unit + 1 SQLite integration), `ds-engine::live_agent_e2e` with Claude Code (1 passed, 5.27s) and `DS_LIVE_AGENT=codex` (1 passed, 10.15s), and `ds-agent::live_agents` (2 passed: Claude Code live plan + skills canary `SKILL-CANARY-7Q4` across Claude Code, Codex CLI, OpenCode, and Pi; Gemini CLI skipped without host auth; Goose not installed).
- **Packaging, signing & incident drills**: `env -u CARGO_TARGET_DIR ./packaging/macos/build_dmg.sh` built `dist/TableX.app` (41 MB) and `dist/TableX-0.1.4-arm64.dmg` (14 MB, SHA-256 `693fbbdeb3146201930d63ce224a8458e5d022bbca1d06f51d7aceccc90fa5ed`). Confirmed zero `design-gallery` files/symbols/strings, valid DMG integrity (`hdiutil verify`), passing ad-hoc `codesign --verify --deep --strict`, passing `--self-check` on isolated `HOME`, and rollback drill against published `v0.1.4` release (`shasum -a 256 -c`, `hdiutil verify`, `--self-check`, `PRAGMA integrity_check` → `ok`). Uploaded assets to GitHub **draft** pre-release `v0.1.4-prod-rc` (`isDraft: true`).
- **Release blocker (Gatekeeper / AC13)**: `security find-identity -v -p codesigning` returned 0 valid identities; `DEVELOPER_ID_APP` and `NOTARY_KEYCHAIN_PROFILE` are unset. `spctl -a -vv` rejected `TableX.app` (exit 3) and `spctl --assess --type open` rejected `dist/TableX-0.1.4-arm64.dmg` (`source=no usable signature`, exit 3). Public launch status remains **NO-GO (BLOCKED BY EXTERNAL CREDENTIAL)** until signed and notarized with Apple Developer ID credentials.

## Autonomous deep audit & hardening loop (03/12/2026)

- **Dependency hygiene (`1216d3e`)**: Updated yanked `pin-project-lite` (`0.2.18` → `0.2.19`) and `sha2` (`0.11.2` → `0.11.3`). `cargo audit` now reports **0 CVEs** and **0 yanked warnings** (9 upstream unmaintained warnings remain).
- **SQL parser & analyzer fixes (`c3d9d7c`)**: Fixed non-ASCII UTF-8 byte boundary slicing inside PostgreSQL dollar-quoted strings, `#` empty-comment newline skipping in MySQL/MariaDB statement splitting, and `#` comment / multiline keyword handling in `analyze_destructive_sql` (`ds-db-core`: 7 passed, 0 failed).
- **Cloud CLI hardening & tests (`d10ceac`)**: Enforced `cmd.env_clear()` + explicit allowlisted env vars in `ds-cloud::run_cli_json`, expanded `AuthExpired` classification (including `aws login`), rejected empty GCP access tokens, replaced silent malformed-JSON fallbacks with explicit `HelperFailed` errors, stopped swallowing `AuthExpired` / dual helper failures in Azure discovery, and added 6 offline stub-CLI integration tests (`ds-cloud`: 6 passed, 0 failed).
- **Transport probe & redaction hardening (`273c089`, `73f11f9`)**: Dropped removed `kubectl --short` flag in `DefaultToolchainSupervisor`, allowlisted env in `detect_helper`, added 6 transport unit tests (`ds-transport`: 8 passed, 0 failed), and broadened `ds-diagnostics::redact` for GitHub, `sk-`, `AIza`, OTP, passphrase, and session-token values (`ds-diagnostics`: 3 passed, 0 failed).
- **Live MariaDB E2E & UI hygiene (`f954aff`)**: Removed unused `diagnostic_stage_row` import / `#[allow(unused_imports)]` in `ds-desktop-ui` and added `live_mariadb_full_workflow_types_introspection_conflict_and_readonly` (`LIVE_MARIADB_PORT`). Seeded Kiri containers passed all 3 engine workflows (`LIVE_PG_PORT=15432`, `LIVE_MYSQL_PORT=13306`, `LIVE_MARIADB_PORT=13307`: 3 passed, 0 failed).
- **Final local verification**: `cargo fmt --all -- --check`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, `cargo clippy --workspace --locked --all-targets --all-features -- -D warnings`, `cargo about generate`, `cargo test --workspace --locked` (**40 suites, 263 passed, 0 failed, 4 ignored**), `cargo test --locked -p ds-desktop-ui --features preview` (**45 passed**), `ds-credential-store live_keychain` (**1 passed**), `ds-engine::live_agent_e2e` (**Claude Code passed**; Codex CLI hit host usage limit until 2:58 AM), and `ds-agent::live_agents` (**2 passed**: Claude Code, OpenCode, Pi canary `SKILL-CANARY-7Q4`; Codex skipped on host usage limit, Gemini skipped without host auth).
- **Release candidate `v0.1.4-prod-rc2`**: Built clean ARM64 DMG (`TableX.app` 41 MB, `TableX-0.1.4-arm64.dmg` 14 MB, SHA-256 `69cb180ebcaeb09e674062eaad1371dadfd6cfd71d7cf5a5705b9949b377c605`) with zero `design-gallery` files/symbols/strings, valid `hdiutil verify`, valid ad-hoc `codesign --verify --deep --strict`, and clean `--self-check`; Gatekeeper still rejects pending `DEVELOPER_ID_APP` + `NOTARY_KEYCHAIN_PROFILE`.

## TableX 0.1.5 release (04/12/2026)

- **Version bump**: Updated workspace version in `Cargo.toml` and `Cargo.lock` from `0.1.4` to `0.1.5` (`cargo update --workspace --offline` updated only the 15 internal workspace crates), and updated `packaging/macos/Info.plist` to `CFBundleShortVersionString` `0.1.5` and `CFBundleVersion` `6`.
- **Workspace quality gates**: `cargo fmt --all -- --check` passed; `cargo clippy --workspace --locked --all-targets -- -D warnings` passed; `cargo test --workspace --locked` passed (`40` suites, `263 passed`, `0 failed`, `4 ignored`).
- **ARM64 packaging & verification**: `env -u CARGO_TARGET_DIR ./packaging/macos/build_dmg.sh` built `dist/TableX.app` (`41M`) and `dist/TableX-0.1.5-arm64.dmg` (`14M`, `14,818,528` bytes, SHA-256 `0486d8cdfc45b73f2089c788fc0d17d760ccfdcef332a754d69bca2990d4b815`). Verified `design-gallery` absence (`dist/TableX.app/Contents/MacOS/design-gallery` absent and `0` `design-gallery` strings in `tablex` binary), bundled licences (`TableX.txt`, `OFL-PlusJakartaSans.txt`, `OFL-IBMPlexMono.txt`), `Info.plist` `0.1.5` (`6`), `(cd dist && shasum -a 256 -c TableX-0.1.5-arm64.dmg.sha256)` (`OK`), `hdiutil verify dist/TableX-0.1.5-arm64.dmg` (`VALID`), `codesign --verify --deep --strict --verbose=2 dist/TableX.app` (`valid on disk / satisfies its Designated Requirement`), and `dist/TableX.app/Contents/MacOS/tablex --self-check` (`Self-check completed cleanly.`, `Strict Prod RO: true`).
- **Signing status**: Ad-hoc signed locally with no Apple notarisation (`0 valid identities found` on the local build host; `DEVELOPER_ID_APP` and `NOTARY_KEYCHAIN_PROFILE` unset).

## TableX 0.1.6 release (21/12/2026)

- **Version bump & multi-arch support**: Updated workspace version in `Cargo.toml` and `Cargo.lock` from `0.1.5` to `0.1.6` (15 internal workspace crates), `packaging/macos/Info.plist` to `CFBundleShortVersionString` `0.1.6` and `CFBundleVersion` `7`, and `rust-toolchain.toml` targets to `aarch64-apple-darwin` and `x86_64-apple-darwin`. Added architecture-aware helper metadata and remediation strings (`crates/transport/src/toolchain.rs`, `crates/transport/src/provider.rs`), `--arch <arm64|amd64|all>` multi-arch packaging with per-target `LSArchitecturePriority`, `cargo-about` dependency licence generation, and DMG signing (`packaging/macos/build_dmg.sh`), and updated `README.md` install guidance.
- **Security dependency patches**: Updated `serde_json` (`1.0.154` → `1.0.157`, resolving `RUSTSEC-2026-0649`, `RUSTSEC-2026-0650`, and `RUSTSEC-2026-0659`) and yanked `serde`/`serde_core`/`serde_derive` (`1.0.229` → `1.0.230`). `cargo audit --no-fetch` against 1,667 advisories (941 dependencies) reported **0 vulnerabilities** and **0 yanked warnings** (9 pre-existing upstream unmaintained warnings remain).
- **Static, licence & unit/preview gates**: `bash -n packaging/macos/build_dmg.sh`, `cargo fmt --all -- --check`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, and `cargo clippy --workspace --locked --all-targets --all-features -- -D warnings` passed. `cargo about generate --locked --fail` passed for both `aarch64-apple-darwin` (610 KB) and `x86_64-apple-darwin` (610 KB). `cargo test --workspace --locked` passed (`40` suites, `264 passed`, `0 failed`, `4 ignored`, including `pinned_manifests_match_host_architecture`), and `cargo test --locked -p ds-desktop-ui --features preview` passed (`45 passed`, including `shortcut_tests`).
- **Live E2E verification**:
  - macOS Keychain (`cargo test --locked -p ds-credential-store live_keychain -- --ignored --nocapture`): **1 passed**.
  - Live Kiri Docker engines (`LIVE_PG_PORT=15432 LIVE_MYSQL_PORT=13306 LIVE_MARIADB_PORT=13307 cargo test --locked -p ds-engine --test live_pg_mysql -- --nocapture`): **3/3 passed** (PostgreSQL 16, MySQL 8.4, MariaDB 11; disposable `ds-test-*` containers removed afterwards).
  - Live local agent CLIs: `live_agent_e2e` passed for **Claude Code** (`15.37s`) and **OpenCode** (`4.09s`); `live_agents` passed (`2/2`, canary `SKILL-CANARY-7Q4` verified on Claude Code and OpenCode; Codex CLI v0.169.0 skipped due to host usage limit until 11:21 AM; Gemini CLI skipped with exit 41 / no auth method; Pi and Goose not installed).
- **Signed, notarized & stapled DMGs** (signed with `Developer ID Application: Luong Phung (ZTZ97MW6RM)`, Team ID `ZTZ97MW6RM`, Hardened Runtime `0x10000`, timestamped, notarized via `tablex-notary` profile, stapled, `design-gallery` excluded with `0` strings in both binaries, all 5 licence files bundled):
  - **ARM64 (`aarch64-apple-darwin`)**: `dist/arm64/TableX.app` (`41M`), `dist/TableX-0.1.6-arm64.dmg` (`14,902,779` bytes / `15M`), Notary submission ID `2a1cf233-14ea-4778-acd5-292ac468381a` (`Accepted`), post-staple SHA-256 `d5c69bf32e0dd0196a57c991503959adf93a7c95798ac7e8aa613a285a6d813d`.
  - **AMD64 (`x86_64-apple-darwin`)**: `dist/amd64/TableX.app` (`42M`), `dist/TableX-0.1.6-amd64.dmg` (`15,774,900` bytes / `16M`), Notary submission ID `c0f8b08e-3883-44d4-a7ab-44aca77ff209` (`Accepted`), post-staple SHA-256 `04b0250cd7a6e6836ae85fd83b1866cf821ba9c81f798b829cb6a27dd108f538`. (An earlier interrupted upload `d342ac29-18f2-4d54-9134-b12cdb292dc8` was superseded by `c0f8b08e-3883-44d4-a7ab-44aca77ff209`.)
- **Mounted DMG & Gatekeeper verification**: Both DMGs passed `shasum -a 256 -c`, `hdiutil verify` (`VALID`), `xcrun stapler validate`, and `spctl --assess --type open --context context:primary-signature -v` (`accepted`, `source=Notarized Developer ID`). Mounted read-only `TableX.app` bundles verified the `Applications` symlink, `design-gallery` absence, `lipo -archs` (`arm64` / `x86_64`), `codesign --verify --deep --strict`, `spctl -a -vv` (`accepted`, `source=Notarized Developer ID`), and isolated `HOME` `--version` (`TableX 0.1.6`) + `--self-check` (`Strict Prod RO: true`, exit 0; native for `arm64`, Rosetta 2 `arch -x86_64` for `amd64`).
