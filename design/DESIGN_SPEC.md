# Database Studio – UI/UX Design Specification

**Version:** 2.0 (AI-first on Astryx Neutral) · **Date:** 28/11/2026
**Platform:** macOS 14+ (Apple Silicon, native Rust + GPUI, no WebView)
**Design system:** [Astryx](https://astryx.atmeta.com/), "Neutral" theme, ported to native tokens in `crates/design-system` (ADR-002, ADR-015)
**Supersedes:** 1.1 "Grok × Muse Neon" (see git history for the previous palette)

---

## 1. Direction

Database Studio is an **AI-first** SQL client. The first thing you see is a question box, not a connection tree. A local agent CLI that you already use (Claude Code, Codex CLI, OpenCode, Gemini CLI, Pi, or Goose) turns a plain-language question into a **plan of SQL steps**; Database Studio shows the plan, and runs only the steps you approve. The classic tools (data grid, SQL editor, structure view) are still there as **canvases** you open from an answer or from the sidebar.

The look follows Astryx Neutral: soft, monochrome-first, calm. Primary actions are near-black in light mode and near-white in dark mode; colour is reserved for meaning (environment, status, risk). Surfaces float on a warm neutral ground with generous radii and low, diffuse shadows, similar in feel to Grok and Meta's AI apps.

### Non-negotiables

1. **The agent proposes, the app executes.** Agents never receive credentials or a live connection. Prompts contain the schema and the question only; result rows are shared only when the user turns that on (Settings › AI & agents, off by default).
2. **Plan mode by default.** Every step waits for approval. **Act mode** runs approved reads automatically; **writes always open the Review dialog**. **Production forces Plan mode** and blocks writes.
3. **Safety is visible.** Production shows a persistent "■ Production · read-only" pill in the title bar, the composer, and dialogs. Environments and statuses always combine a symbol, text, and a tint, never colour alone.
4. **⌘S saves drafts only**, never database changes.
5. **Truthful states.** No fabricated counts, connection states, TLS states, or agent output. Agent failures show the real error with a remediation.

---

## 2. Information architecture

```
Title bar  [new chat]                  ( Search, jump, or ask the agent  ⌘K )      [Production] [theme]
Rail       One engine tile per saved connection (selection bar + ring, status dot, tooltip)
           + Add connection
           Chats · Data & SQL · Connections · Activity · Settings
Sidebar    Chats page only (no collapse control); other pages use the full width
           Selected connection: name, environment, status (Connect)
           New chat ⌘N
           Chats of that connection, newest first ("Review" pill when a write waits)
Main panel one floating panel per page; a chat shows a Context panel on the right
           (connection, agent, tables, queries, Expand in SQL editor)
Dialogs    New/Edit connection · Connection check · Review change · ⌘K palette
```

| Page | Purpose | Key states |
|---|---|---|
| **Ask – home** | Greeting, composer, schema-aware suggestions | First run (no connections), not connected (connect cards; production says "Review & connect"), connected (suggestions), production banner |
| **Ask – chat** | Question bubbles, agent plan cards, results, follow-ups; follows the newest message while the reader is near the bottom; Context panel with Expand in SQL editor | Planning, plan ready, step running, step done (result preview), step failed (Run again), blocked, summarising (opt-in), agent error with remediation |
| **Data & SQL** | Explorer column + tabbed canvases (data grid, SQL editor, structure) | Loading, empty, large OFFSET warning, read-only lock, no-PK edit blocked, pending changes, conflict, editor error with "Fix with agent" |
| **Connections** | Profiles grid, cloud accounts, resource picker | Empty, connecting, connected, verify/expired SSO, permission denied with manual fallback |
| **Activity** | Query history | Empty, populated, production SQL omitted |
| **Settings** | Appearance, AI & agents, privacy, helper toolchain | Agents found/missing, helpers installed/missing |

### Dialogs

- **New / Edit connection** – paste a connection string to prefill, four steps (General, Connectivity, Authentication, Advanced & safety), tunnel route preview, production auto read-only notice, Check connection / Save / Save & connect.
- **Connection check** – seven staged checks with Pass / Warn / Fail / Skip, timings, remediation, sanitised JSON export, and "Ask the agent to explain" built from stage summaries only.
- **Review change** – the exact SQL, connection and environment, destructive warning, "writes are never retried" note; Run is disabled when the policy blocks the step.
- **⌘K palette** – the first row always offers "Ask <agent>: “…”"; then commands, connections, and threads.

---

## 3. The conversation model

| Concept | Rule |
|---|---|
| Thread | Bound to one connection profile and one agent. Title = first question (48 characters). |
| Turn | A question plus the agent's plan: summary, steps, optional answer, follow-up chips. |
| Step | One SQL statement with a title and rationale, classified **Read** or **Write** by `ds_agent::classify_sql_access` (multi-statement, `SELECT … INTO`, `FOR UPDATE`, CTE writes, and writing PRAGMAs count as writes). |
| Policy | `ds_agent::step_policy`: Plan → every step **Waiting for you**; Act → reads **Queued** and auto-run; writes → **Review change…**; production or read-only profile → writes **Blocked** with the reason. |
| Results | First 8 rows × 6 columns inline, with row count, timing, and preview-cap note; "Open in editor" hands the SQL to a SQL canvas. |
| Summary | Only when "Share result rows with the agent" is on: up to the configured row limit (default 50) is sent for a short answer. |

Composer controls, left to right: attach (reserved), **connection chip** (name, environment badge, "offline" when not connected), **agent chip** (detected CLIs with path, version, Ready / Not installed, Re-scan), **Plan | Act** segmented control (Act shows a lock on production), mode hint, **send**.

---

## 4. Tokens (Astryx Neutral)

Token names are the `AstryxTokens` fields in `crates/design-system/src/tokens.rs`. Every text pair is covered by the WCAG AA tests in that file.

| Token | Light | Dark | Role |
|---|---|---|---|
| `canvas` / `rail` | `#F1F1F1` | `#1B1B1B` | Window ground and sidebar |
| `surface` | `#FFFFFF` | `#262626` | Main panel, cards |
| `popover` | `#FFFFFF` | `#303030` | Composer, popovers, dialogs |
| `sunken` | `#F7F7F7` | `#1F1F1F` | Code blocks, grid headers |
| `surface_raised` | `#0000000F` | `#FFFFFF1A` | Chips, secondary buttons, selected rows |
| `surface_hover` | `#0000000D` | `#FFFFFF0D` | Hover overlay |
| `border` / `border_subtle` / `border_strong` | `#00000014` / `#0000000D` / `#D4D4D4` | `#FFFFFF1A` / `#FFFFFF0F` / `#525252` | Hairlines |
| `text_primary` / `text_secondary` / `text_muted` / `text_disabled` | `#0A0A0A` / `#474747` / `#5E5E5E` / `#919191` | `#F5F5F5` / `#A3A3A3` / `#9A9A9A` / `#5C5C5C` | Text |
| `accent` / `on_accent` | `#1B1B1B` / `#FFFFFF` | `#F1F1F1` / `#111111` | Primary actions |
| `info` / `info_bg` | `#0067CE` / `#E3EEFF` | `#A1CAFF` / `#253C5A` | Links, running |
| `focus_ring` / `selection` | `#0074E2` / `#0074E21F` | `#6D9CFE` / `#6D9CFE33` | Focus, active cell |
| `success` / `success_bg` | `#1F6B22` / `#E3F2E2` | `#90CA90` / `#2B422B` | Pass, connected, DEV |
| `warning` / `warning_bg` | `#735A00` / `#FFF3CC` | `#EEC448` / `#453A1C` | Writes, staging, pending edits |
| `danger` / `danger_bg` | `#B01F26` / `#FFE7E4` | `#FFAEA7` / `#5B2B28` | Errors, destructive |
| `prod_fg` / `prod_bg` | `#8A0011` / `#FFE7E4` | `#FFAEA7` / `#5B2B28` | Production pill |
| `accent_secondary` / `_bg` | `#5C0E6C` / `#F7E6FB` | `#EAACF8` / `#4A2F51` | Types, inspector |

Environment badges: **○ LOCAL** (neutral), **◇ DEV** (success tint), **△ STAGING** (warning tint), **■ PROD** (production tint).

### SQL syntax (Tree-sitter)

| Token | Light (on `#FFFFFF` / `#F7F7F7`) | Dark (on `#1F1F1F` / `#262626`) |
|---|---|---|
| Keyword, type | `#6B187C` | `#EFA8FF` |
| String | `#0B5615` | `#A4D6A3` |
| Number, constant | `#733100` | `#FFB37E` |
| Function | `#00458C` | `#A1CAFF` |
| Comment, punctuation | `#525252` | `#B9B9B9` |

### Shape, size, and type

- Radius: inner 6, element 10 (buttons, inputs, tabs), container 12 (cards), panel 16 (main panel, popovers, toasts), chat 24 (composer, palette), page 28 (dialogs), full (pills, avatars).
- Element height: small 28, medium 32, large 36. Composer ~110 tall.
- Shadows: `shadow_low` (panel, cards), `shadow_med` (composer), `shadow_high` (popovers, dialogs, toasts); dark mode adds a 1 pt inset ring at 8 % white so edges stay crisp.
- Type: SF Pro (Astryx's default system stack) – display 30/400, H1 22/600, H2 18/600, H3 15/600, body 13.5, label 13/500, small 12, caption 11. SF Mono for SQL, numbers, paths, and identifiers (12.5).
- Sentence case everywhere. No uppercase section labels, glows, gradients, or left-border accent cards.

---

## 5. Components

| Component | Implementation | States |
|---|---|---|
| Button (`soft_button`) | Primary, Secondary, Ghost, Destructive × Small/Medium/Large | default, hover, disabled |
| Chip (`chip`) | Pill, used for suggestions, follow-ups, filters | default, hover, selected |
| Icon button (`icon_button_base`) | 28 pt square, radius 10 | default, hover, active |
| Environment badge (`env_badge`) | symbol + text + tint | LOCAL, DEV, STAGING, PROD |
| Engine mark (`engine_badge`, `engine_glyph`) | Simple Icons brand glyph for PostgreSQL, MySQL (dolphin only), MariaDB, and SQLite in its brand colour, on a tinted tile; always next to the connection or engine name | light, dark (glyph keeps ≥ 3:1 against its tile) |
| Status pill (`status_pill`) | tinted text pill | Neutral, Accent, Violet, Success, Warning, Danger |
| Composer | `ask.rs::render_composer` | idle, busy (spinner), no agent, production (Act locked), pickers open |
| Plan step card | `ask.rs::render_step` | waiting, queued, running, done (preview), failed, skipped, blocked, write (warning border) |
| Banner (`state_banner`) | tinted card with optional "What to do" line | Neutral, Accent, Success, Warning, Danger |
| Diagnostic stage (`diagnostic_stage_row`) | symbol dot + title + pill + timing + remediation | Pending, Running, Pass, Warn, Fail, Skip |
| Dialog (`ask.rs::dialog_frame`) | scrim + 28 pt radius popover, header, scrolling body, footer | – |
| Toast (`chrome.rs::render_toasts`) | bottom-right popover | info, error with remediation |

---

## 6. Handoff checklist

1. Figma variables named exactly as the token table, with Light and Dark modes.
2. Component sheet for the components above, with hover, focus-visible, disabled, and error states.
3. Artboards at 1320 × 840 and a 900 × 600 narrow check for: Ask home (first run, connected, agent picker open, production), Ask thread (planning, plan ready, Act running, write review, blocked, agent error), Data & SQL (grid, pending changes, read-only), SQL editor (error with "Fix with agent", destructive confirm), Connections, Activity, Settings › AI & agents, and the four dialogs.
4. The SQL syntax palette above on both editor grounds.
5. App icon: 1024 × 1024 macOS squircle, monochrome ground with a single soft spark mark, no text.
