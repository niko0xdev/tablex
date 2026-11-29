# Database Studio – UI/UX Design Specification

**Version:** 3.0 (AI-first on Aurora) · **Date:** 29/11/2026
**Platform:** macOS 14+ (Apple Silicon, native Rust + GPUI, no WebView)
**Design system:** Aurora workspace design system, ported to native tokens in `crates/design-system` (ADR-002, ADR-015)
**Supersedes:** 2.0 "Astryx Neutral" and 1.1 "Grok × Muse Neon" (see git history for the previous palettes)

---

## 1. Direction

Database Studio is an **AI-first** SQL client. The first thing you see is a question box, not a connection tree. A local agent CLI that you already use (Claude Code, Codex CLI, OpenCode, Gemini CLI, Pi, or Goose) turns a plain-language question into a **plan of SQL steps**; Database Studio shows the plan, and runs only the steps you approve. The classic tools (data grid, SQL editor, structure view) are still there as **canvases** you open from an answer or from the sidebar.

The look follows Aurora: warm paper neutrals, one violet accent for primary actions and focus, and calm, tinted meaning colours (environment, status, risk). The main panel floats on the paper ground with a 1 pt hairline ring rather than a heavy shadow. Buttons, chips, segmented tracks, and status pills are full pills; identity marks (engines, agents, providers) sit on pastel tiles. Type is Plus Jakarta Sans for the interface and IBM Plex Mono for SQL, values, and paths.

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

## 4. Tokens (Aurora)

Token names are the `AstryxTokens` fields in `crates/design-system/src/tokens.rs`. Every text pair is covered by the WCAG AA tests in that file.

| Token | Light | Dark | Role |
|---|---|---|---|
| `canvas` / `rail` / `sunken` | `#F5F3EE` | `#1A1917` | Paper ground, sidebar, code blocks, editor |
| `surface` | `#FFFFFF` | `#232220` | Main panel, cards |
| `popover` | `#FFFFFF` | `#232220` | Composer, popovers, dialogs (lifted by ring and shadow) |
| `surface_raised` | `#EFECE5` | `#2A2825` | `soft`: chips, secondary buttons, segmented tracks, keycaps |
| `active` | `#EBE7DF` | `#302E2A` | `act`: current navigation row, chip hover |
| `surface_hover` | `#2A27230D` | `#FFFFFF0D` | Hover overlay |
| `border` / `border_subtle` / `border_strong` | `#E4E0D7` / `#ECE9E2` / `#D2CDC2` | `#34322E` / `#2C2A27` / `#46433D` | `line`, `line-strong` |
| `text_primary` / `text_secondary` / `text_muted` / `text_disabled` | `#1F1D1A` / `#5F5A52` / `#69645A` / `#8A847A` | `#ECEBE6` / `#A39F96` / `#9A968D` / `#5F5B54` | Text (`text_muted` is Aurora `faint`, darkened to pass AA) |
| `on_ink` | `#FFFFFF` | `#14131F` | Text on an ink fill (selected chip) |
| `accent` / `accent_hover` / `on_accent` | `#6D28D9` / `#5B21B6` / `#FFFFFF` | `#A78BFA` / `#B9A3FB` / `#14131F` | Primary actions (`g`, `g-d`) |
| `accent_secondary` / `_bg` | `#5B21B6` / `#EFE9FF` | `#D8B4FE` / `#24164A` | Accent text on its tint, types, inspector |
| `focus_ring` / `selection` | `#6D28D9` / `#6D28D91F` | `#A78BFA` / `#A78BFA33` | Focus, active cell |
| `info` / `info_bg` | `#0E7490` / `#DCF4F8` | `#22D3EE` / `#0F2C36` | Running, links |
| `success` / `success_bg` | `#166534` / `#DCFCE7` | `#86EFAC` / `#12301C` | Pass, connected, DEV |
| `warning` / `warning_bg` | `#A8570A` / `#FBF0E2` | `#F2A65A` / `#2F2416` | Writes, staging, pending edits |
| `danger` / `danger_bg` | `#B42318` / `#FDECEA` | `#FF8A7C` / `#3A201C` | Errors, destructive |
| `prod_fg` / `prod_bg` | `#8F1C13` / `#FDECEA` | `#FFB4A9` / `#3A201C` | Production pill |

Pastel tiles (`Tint`, foreground / background, all ≥ 4.5:1): lilac `#5B3FB5`/`#EFEAFC` (dark `#BCAAF2`/`#2A2540`), peach `#A4502A`/`#FDEEE4` (`#F1B391`/`#36281F`), sky `#235F9A`/`#E6F1FB` (`#93C2EE`/`#1C2A38`), butter `#7D6310`/`#FBF4DC` (`#E5CF7F`/`#34301C`), rose `#A33A57`/`#FCEBEF` (`#F29DB4`/`#3A2229`), mint `#1F6B45`/`#E3F4EA` (`#86D7A8`/`#15291E`), ink `#1F1D1A`/`#ECE9E4` (`#ECEBE6`/`#252B28`).

Environment badges: **○ LOCAL** (neutral), **◇ DEV** (success tint), **△ STAGING** (warning tint), **■ PROD** (production tint).

### SQL syntax (Tree-sitter)

| Token | Light (on `#FFFFFF` / `#F5F3EE`) | Dark (on `#1A1917` / `#232220`) |
|---|---|---|
| Keyword, type | `#5B21B6` | `#BCAAF2` |
| String | `#1F6B45` | `#86D7A8` |
| Number, constant | `#A4502A` | `#F1B391` |
| Function | `#235F9A` | `#93C2EE` |
| Comment, punctuation | `#5F5A52` | `#A39F96` |

### Shape, size, and type

- Radius: full for buttons, chips, segmented tracks and segments, status pills, icon buttons, and avatars; inner 6 (keycaps, inline code), element 10 (navigation rows, inputs), container 12 (cards, main panel), card 14 (list rows, quick starts), panel 16 (notes, banners, dialogs), chat 22 (thread composer), page 26 (home composer). Tracks that wrap onto two lines use 16.
- Element height: small 28, medium 32 (small pills, chips, segments), large 36 (pill buttons); navigation rows 34. Composer about 110 tall, at most 760 wide.
- Shadows are warm (`rgba(42, 39, 35, a)`): `shadow_low` is barely there because cards use a 1 pt `line` ring; `shadow_med` (`0 6 24`, .06) for the composer; `shadow_high` (`0 12 32`, .12 light, .40 dark) for menus, popovers, and dialogs. Dark mode adds a 1 pt inset ring at 6 % white.
- Type: Plus Jakarta Sans (embedded, SIL OFL 1.1) – display 34/700, H1 26/600, H2 18/600, H3 15/600, body 14, label 13/500, small 12.5, caption 11.5; status pills 12/500. IBM Plex Mono (embedded, SIL OFL 1.1) for SQL, numbers, paths, and identifiers (12.5). See `crates/design-system/assets/fonts/README.md`.
- Sentence case everywhere. No uppercase section labels, glows, gradients, or left-border accent cards.

---

## 5. Components

| Component | Implementation | States |
|---|---|---|
| Button (`soft_button`, `button_colours`) | Pill: Primary (violet), Secondary (`soft`), Ghost, Destructive (`soft` + danger text), Line (surface + ring), Tint (violet tint) × Small/Medium/Large | default, hover, disabled |
| Chip (`chip`) | `soft` pill for suggestions, follow-ups, filters; ink when selected | default, hover, selected |
| Segmented control (`segmented_track`, `segment`, `settings::seg_track`) | `soft` pill track; the selected segment lifts onto `surface` | default, hover, selected |
| Navigation row (`nav_row`) | 34 pt, radius 10, `active` fill and semibold when current (primitive only; the chrome does not use it yet) | default, hover, current |
| Switch (`switch_toggle`) | 38 × 22 pill, violet with an `on_accent` knob when on, `switch_off` track with a white knob when off (3:1 or more) | off, on, locked |
| Tile (`tint_tile`) | pastel rounded square for identity marks | lilac, peach, sky, butter, rose, mint, ink |
| Icon button (`icon_button_base`) | 28 pt round | default, hover, active |
| Environment badge (`env_badge`) | symbol + text + tint | LOCAL, DEV, STAGING, PROD |
| Engine mark (`engine_badge`, `engine_glyph`) | Simple Icons brand glyph for PostgreSQL (sky tile), MySQL (dolphin only, butter), MariaDB (peach), and SQLite (mint), tinted with its tile's foreground; always next to the connection or engine name | light, dark (glyph keeps ≥ 4.5:1 against its tile) |
| Status pill (`status_pill`) | tinted text pill | Neutral, Accent, Violet, Success, Warning, Danger |
| Composer | `ask.rs::render_composer` | idle, busy (spinner), no agent, production (Act locked), pickers open |
| Plan step card | `ask.rs::render_step` | waiting, queued, running, done (preview), failed, skipped, blocked, write (warning border) |
| Banner (`state_banner`) | tinted card with optional "What to do" line | Neutral, Accent, Success, Warning, Danger |
| Diagnostic stage (`diagnostic_stage_row`) | symbol dot + title + pill + timing + remediation | Pending, Running, Pass, Warn, Fail, Skip |
| Dialog (`ask.rs::dialog_frame`) | warm scrim + rounded popover, header, scrolling body, footer | – |
| Toast (`chrome.rs::render_toasts`) | bottom-right popover | info, error with remediation |

---

## 6. Handoff checklist

1. Figma variables named exactly as the token table, with Light and Dark modes.
2. Component sheet for the components above, with hover, focus-visible, disabled, and error states.
3. Artboards at 1320 × 840 and a 900 × 600 narrow check for: Ask home (first run, connected, agent picker open, production), Ask thread (planning, plan ready, Act running, write review, blocked, agent error), Data & SQL (grid, pending changes, read-only), SQL editor (error with "Fix with agent", destructive confirm), Connections, Activity, Settings › AI & agents, and the four dialogs.
4. The SQL syntax palette above on both editor grounds.
5. App icon: 1024 × 1024 macOS squircle, Aurora violet ground with a single white spark mark, no text.
