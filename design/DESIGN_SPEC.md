# Database Studio — UI/UX Design Specification (Designer Handoff)

**Version:** 1.1 (Grok × Muse Desktop Neon Baseline) · **Date:** 2026-11-27  
**Platform:** macOS 14+ (Apple Silicon ARM64, Native Rust + GPUI — no WebView/Electron)  
**Visual Direction:** **Grok** (calm, centered obsidian stage, bold pill command bar, crisp focus hierarchy) × **Muse Desktop** (floating rounded workspace panels, 52pt left icon activity rail, tactile hairline borders) + **Neon Obsidian** semantic palette (WCAG 2.1 AA verified)  
**Structural Reference:** Astryx Native semantics (lightweight desktop information density, accessible states, clear safety affordances)

---

## 1. Design Principles & Non-Negotiables

1. **Obsidian Depth, Controlled Neon**: Neon colors are **semantic signals and focus accents**, never noisy full-screen gradients. 90%+ of pixels stay deep neutral obsidian (`#08090E` / `#10131E`) so data grids and SQL remain effortless to read for 8+ hours.
2. **Native macOS Craft**: Unified transparent titlebar with macOS traffic lights (`x: 9pt, y: 9pt`), native menus, standard shortcuts (`⌘K`, `⌘N`, `⌘T`, `⌘W`, `⌘↩`, `⌘S`), SF Pro UI typography, and `SF Mono` for SQL/numbers/DDL/IDs.
3. **Floating Modularity (Muse Pattern)**: Workspace panes (Activity Rail, Connections Sidebar, Main Canvas, Cell Inspector) float inside the obsidian window frame with `6pt` outer gutters and `12pt` corner radii, creating clean visual separation without heavy drop shadows.
4. **Safety Cannot Be Hidden**:
   - **Production (`PROD`)** connections MUST show a persistent high-contrast Neon Crimson badge (`▲ PROD · READ-ONLY`) across titlebar, sidebar, tabs, and confirmation dialogs.
   - **Never rely on color alone**: every environment (`LOCAL` / `DEV` / `STAGING` / `PROD`) and status (`Connected`, `PASS`, `WARN`, `FAIL`) combines **icon/symbol + text label + border**.
   - **`⌘S` saves local SQL drafts only** — NEVER binds to committing database writes.
5. **Truthful States Only**: Every screen must design all 8 states: `Default`, `Loading`, `Empty`, `Error`, `Permission Denied`, `Disconnected`, `Disabled`, and `Keyboard Focus`. Never design fake/mocked counts or ambiguous TLS states.

---

## 2. Color System (Figma Variables)

All foreground/background pairs below are verified to meet **WCAG 2.1 AA (≥ 4.5:1)**.

### 2.1 Neon Dark (Default Theme — Obsidian)

| Token Name | Hex | Role / Usage | Contrast Verified |
|---|---|---|---|
| `bg/canvas` | `#08090E` | Window backdrop & gutters between floating panes | Base |
| `bg/rail` | `#0C0E16` | Left 52pt vertical Activity Rail | Base |
| `bg/surface` | `#10131E` | Floating panels (Sidebar, Main Workspace, Inspector, Cards) | Base |
| `bg/surface-raised` | `#161A29` | Interactive cards, segmented controls, grid zebra alternate, keycaps | Base |
| `bg/surface-hover` | `#1D2336` | Hover state for rows, rail buttons, ghost actions | Base |
| `border/default` | `#252C44` | Primary 1pt hairline borders on panels, cards, inputs | — |
| `border/subtle` | `#191E30` | Internal hairlines, grid cell dividers, section separators | — |
| `border/glow` | `#00E5FF` | Active tab, focused input, selected grid cell, active rail item | — |
| `text/primary` | `#F2F6FF` | Primary headings, table cell data, active labels | 18.2:1 on canvas |
| `text/secondary` | `#9BA8C7` | Descriptions, metadata, inactive tabs, column details | 7.9:1 on canvas |
| `text/muted` | `#6D7999` | Placeholders, row numbers (`#`), `NULL` badges, timestamps | — |
| `text/disabled` | `#4C5570` | Disabled controls & unavailable engine actions | — |
| `accent/cyan` | `#00E5FF` | Primary CTA, active focus, active tab/cell highlight, SQL icon | 13.0:1 on canvas |
| `accent/cyan-hover` | `#4DF0FF` | Primary CTA hover | — |
| `accent/on-cyan` | `#06080D` | Text/icon on Electric Cyan buttons | 13.4:1 |
| `accent/selection` | `#0D283A` | Active row/cell/pill fill (deep cyan tint) | — |
| `accent/violet` | `#B975FF` | Cloud identity, type pills (`numeric`, `uuid`, `jsonb`), `LOCAL` badge | — |
| `accent/violet-bg` | `#24153B` | Subtle fill for violet pills & icons | — |
| `status/success` | `#00F5A0` | Connected dot, `PASS` stage, committed confirmation | 10.6:1 on `success-bg` |
| `status/success-bg` | `#07291E` | Success banner/pill fill | — |
| `status/warning` | `#FFC857` | `STAGING`, `WARN` stage, pending edits border, MySQL DDL notice | — |
| `status/warning-bg` | `#2E2208` | Warning banner/pill fill | — |
| `status/danger` | `#FF4D79` | Errors, `FAIL` stage, optimistic concurrency conflicts, destructive alerts | — |
| `status/danger-bg` | `#330E1A` | Danger banner/pill fill | — |
| `prod/bg` | `#D91E4E` | Persistent Production badge fill | 5.2:1 with `#FFFFFF` |
| `prod/fg` | `#FFFFFF` | Production badge text & alert icon | — |
| `prod/border` | `#FF4D79` | Luminous crimson outer border on Production badge | — |

### 2.2 Neon Light (Alternate Theme)

| Token Name | Hex | Role / Usage |
|---|---|---|
| `bg/canvas` | `#F5F7FC` | Window backdrop & gutters |
| `bg/rail` | `#ECEFF8` | Left Activity Rail |
| `bg/surface` | `#FFFFFF` | Floating panels & cards |
| `bg/surface-raised` | `#F0F4FC` | Zebra rows, segmented controls |
| `bg/surface-hover` | `#E6ECF8` | Hover fill |
| `border/default` | `#D5DFF0` | Primary borders |
| `border/subtle` | `#E5ECF7` | Grid hairlines |
| `text/primary` | `#0E1320` | Primary text |
| `text/secondary` | `#475470` | Secondary text |
| `accent/cyan` | `#005CE6` | Primary electric cobalt accent (`#FFFFFF` on-accent) |
| `accent/violet` | `#7C3AED` | Secondary cyber violet (`#F2EBFF` bg) |
| `status/success` | `#047857` | Connected / Pass (`#E6FAF3` bg) |
| `status/warning` | `#9A5B00` | Warning / Staging (`#FEF6E4` bg) |
| `status/danger` | `#C81E4A` | Error / Prod (`#FDECEF` bg) |

---

## 3. Typography, Spacing, Radii & Grid Density

### 3.1 Typography (System Native — Do Not Bundle Proprietary Fonts)
- **UI Sans**: macOS SF Pro (`.AppleSystemUIFont`)
- **Code / Data / Metrics**: `SF Mono` (tabular numerals for row indices, durations, ports, numeric columns)

| Style | Font | Size | Weight | Line Height | Usage |
|---|---|---|---|---|---|
| `Hero Title` | SF Pro | `26pt` | Bold (700) | `32pt` | Welcome stage headline (`Where are we querying today?`) |
| `Page Title` | SF Pro | `18pt` | Semibold (600) | `24pt` | Wizard, Cloud Accounts, Diagnostics, History, Settings |
| `Card Title` | SF Pro | `13.5pt` | Semibold (600) | `18pt` | Quick action tiles, cloud account cards |
| `Body / Control` | SF Pro | `12.5pt` | Regular/Medium | `18pt` | Sidebar items, form labels, buttons, tabs |
| `Grid Cell` | SF Pro / SF Mono | `12pt` | Regular (400) | `16pt` | Data grid cells (`SF Mono` right-aligned for numbers) |
| `SQL Editor` | SF Mono | `12.5pt` | Regular (400) | `19pt` (1.5×) | Code editor with line numbers & Tree-sitter SQL colors |
| `Caption / Meta` | SF Pro / SF Mono | `11pt` | Regular (400) | `15pt` | Host:port sublines, pagination counters, timestamps |
| `Micro / Badge` | SF Pro / SF Mono | `9.5–10.5pt` | Semibold (600) | `13pt` | `PROD`, `DEV`, `PK`, `NULL`, `NEON`, section headers (`UPPERCASE`) |

### 3.2 Spacing, Radii & Density Scale
- **Spacing scale**: `4 / 6 / 8 / 12 / 16 / 24 / 32 pt`
- **Corner radii**:
  - `sm = 6pt` (keycaps, small row hovers, inline action pills)
  - `md = 8pt` (rail buttons, inputs, segmented tabs, inspector code boxes)
  - `lg = 12pt` (Muse floating panels, cards, banners, diagnostic rows)
  - `xl = 16pt` (hero emblem container)
  - `full = 9999pt` (Grok command pill, `+ Connect` CTA, status/env badges)
- **Grid Row Density Modes** (user-configurable in Settings):
  - `Compact`: `26pt` row height · `28pt` control height
  - `Comfortable` (default): `32pt` row height · `32pt` control height
  - `Spacious`: `40pt` row height · `36pt` control height
- **Motion**: `120–160ms` ease-out micro-transitions (hover glow, panel toggle, drawer open). Respect macOS **Reduce Motion** (`0ms` instant state swap).

---

## 4. Desktop Shell Anatomy & Layout Geometry

- **Target default window**: `1320 × 840 pt` · **Minimum window**: `900 × 600 pt` (auto-collapse Inspector first, then Sidebar on narrow widths — zero overlapping actions).

```text
┌─ ● ● ●   ● Database Studio [NEON] ──── ( 🔍 Jump to connection, table, or SQL... ⌘K ) ──── [▲ PROD] [+ Connect] ─┐ 38pt TitleBar
├──────┬──────────────────────────┬──────────────────────────────────────────────────────────┬──────────────────────┤
│ [⊞]  │ CONNECTIONS           2  │  [⊞ users ×]  [>_ Query 1 ×]  [+]                        │                      │
│ [⊕]  │ [ Filter connections... ]├──────────────────────────────────────────────────────────┤ CELL INSPECTOR       │
│ [☁]  │                          │  public / users   [Data|Structure]  [WHERE...] [↻] [CSV] │                      │
│ [📄] │ ● Kiri PG16       [DEV]  ├──────────────────────────────────────────────────────────┤ amount       [decimal]│
│ [⚡]  │   PostgreSQL · :15432    │ #  │ id        │ ref_uuid     │ amount         │ meta   │ ┌──────────────────┐ │
│      │   [Disconnect] [SQL]     │────┼───────────┼──────────────┼────────────────┼────────┤ │ 9876543210.12345 │ │
│      │   ▾ 📁 public            │  1 │         1 │ 8a4f…91c2    │     100.500000 │ {"ok"} │ └──────────────────┘ │
│      │     ⊞ ledger_entries     │  2 │         2 │ 3c19…04b1    │          [NULL]│ {"ok"} │                      │
│      │                          │    │           │              │                │        │ STAGE SAFE EDIT      │
│      │ ○ Prod Billing [▲ PROD]  │    │           │              │                │        │ [ 100.500000       ] │
│ [◧]  │   PostgreSQL · AWS SSM   │    │           │              │                │        │ [ Stage Update     ] │
│ [☀]  ├──────────────────────────┼──────────────────────────────────────────────────────────┴──────────────────────┤
│ [⚙]  │ ☁ Cloud Accounts      ›  │ 100 rows · offset 0 · 8 ms                                    [← Prev] [Next →] │
├──────┴──────────────────────────┴─────────────────────────────────────────────────────────────────────────────────┤ 26pt StatusBar
│ ● Connected · [● DEV] · PostgreSQL · Direct TCP · TLS Verified (Full)                         Last query: 8 ms   │
└───────────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
  52pt          248pt                              Flexible Main Panel                               288pt
  Rail       Floating Sidebar                 (6pt obsidian gutters around all panes)           Optional Inspector
```

---

## 5. Screen Inventory & Designer Deliverables (P0: UI01–UI16)

| ID | Screen | Layout & Key Elements to Design | Required States |
|---|---|---|---|
| **UI01** | **Welcome (Grok Stage)** | Centered `740pt` hero inside floating surface: glowing cyan `Zap` emblem, `"Where are we querying today?"` headline, `50pt` Grok command pill with embedded `+ New Connection` cyan pill, 3 neon-top-bordered Quick Action tiles (Cyan = PG/MySQL, Violet = SQLite, Mint = Cloud), keyboard shortcut legend. | Default, Empty (0 saved profiles), Recent Profiles list (no auto-connect to Prod) |
| **UI02** | **Sidebar & Explorer** | `248pt` floating panel: search input, grouped connection cards (status dot, name, env badge, engine/host, inline `Connect`/`SQL`/`Clone`/`Delete` controls), expandable schema tree (`Chevron` + `Folder` + `Table2`/`View`), pinned Cloud Accounts footer. | Default, Filtered empty, Connecting, Connected, Disconnected, Delete confirm |
| **UI03** | **New / Edit Connection** | Centered `740pt` modal/page with 4-segment pill bar (`1. General`, `2. Connectivity`, `3. Authentication`, `4. Advanced & Safety`), pill selectors for Engine/Env/Transport/Auth/TLS, Remember Password checkbox (default OFF), footer separating `Test Connection` (left) from `Save` & `Save & Connect` (right). | Default, Validation error inline, SQLite file mode vs Network mode, Production auto-RO notice |
| **UI04** | **Cloud Accounts** | Centered `820pt` page: AWS / GCP / Azure provider pills, profile/project/region/tenant inputs, account list showing verified principal, auth source (explicitly distinguishing `gcloud CLI` vs `ADC`), `Verify`, `Discover`, `Unlink`. | Unlinked empty, Verifying, Verified, Expired SSO (`AuthExpired`), Unlink warning |
| **UI05** | **Cloud Resource Picker** | Discovered DBs & Jump Hosts (RDS, Cloud SQL, Azure Flexible Server, SSM nodes, IAP VMs, Bastions) with `PRIVATE` / `PUBLIC` badges, manual resource ID fallback banner when `List` permission is denied. | Loading, Populated, Permission Denied + Manual Fallback |
| **UI06** | **Tunnel Setup** | Method-specific fields inside Wizard tab 2 (SSH, SOCKS5, K8s port-forward, AWS SSM, GCP Cloud SQL Auth Proxy, GCP IAP+SSH, Azure Bastion+SSH), visual route preview (`Local 127.0.0.1 → Bastion → Original Host TLS`), helper prerequisite notice. | Direct, Single-hop, 2-hop chain, Missing helper warning |
| **UI07** | **Staged Diagnostics** | 7 vertical timeline cards (`Helper Availability → Cloud Identity → Target Validation → Network/Tunnel → TLS Policy → DB Auth → Safe Query SELECT 1`) with `PASS`/`WARN`/`FAIL`/`SKIP` pills, ms timing, per-stage remediation, and `Export Sanitized JSON` button. | Idle, Running stage-by-stage, All Passed, Failed mid-stage with remediation, Exported |
| **UI08** | **Workspace Tabs** | `34pt` tab strip with icon (`Table2` / `Layers` / `SquareTerminal`), title, dirty dot `●`, hover close `×`, `+` SQL tab button; active tab carries `2pt` Electric Cyan top accent border. | Single tab, Overflow tabs, Dirty tab close confirm, Disconnected tab draft preserved |
| **UI09** | **Data Grid** | Spreadsheet grid: `44pt` row `#` gutter, sticky `30pt` header with sort `↑`/`↓` and monospace column type, hairline cell borders, right-aligned monospace numbers, muted `NULL` pills, Electric Cyan active cell ring (`#0D283A` fill), `WHERE` filter bar, `Refresh`, `CSV`/`JSON` export, `← Prev`/`Next →` footer. | Loading, Populated, Empty 0 rows, Large OFFSET warning, Read-only lock, No-PK edit blocked |
| **UI10** | **SQL Editor** | `40pt` toolbar (`Run ⌘↩` cyan CTA, `Run All ⌘⇧↩`, `Cancel`, `Save Draft ⌘S`), split Tree-sitter SQL `Editor` with line numbers (top) + results grid / messages / metrics bar (bottom). Destructive SQL confirmation banner (`DROP`, `TRUNCATE`, unfiltered `DELETE`/`UPDATE`). | Ready, Running + Cancelling, Completed, Preview Cap Reached, Error (SQLSTATE), Destructive Confirm |
| **UI11–12** | **Structure, Indexes & DDL** | Column list with `PK`/`UNIQUE`/`NULL`/`NOT NULL`/default, Indexes & Foreign Keys cards, monospace `DDL Preview` box, and amber dialect warning (e.g., MySQL implicit commit on DDL). | Loaded, Empty indexes, Dialect warning |
| **UI13** | **Pending Changes Drawer** | Docked bottom drawer with `2pt` Laser Amber top border: count badge, parameterized SQL + param count per edit, conflict red border + server mismatch message, `Undo Last`, `Discard All`, and primary `Commit Changes`. | Staged edits, Optimistic Concurrency Conflict (rolled back), Unknown Commit reconciliation alert |
| **UI14** | **Query History** | Searchable list with monospace SQL, profile badge, status pill, ms duration, UTC timestamp, `Open in Tab`, `Purge All History`, and explicit `[SQL text omitted by Production privacy policy]` indicator. | Empty, Populated, Prod redacted entries |
| **UI15** | **Import / Export** | Native macOS file save/open dialogs + CSV import preview modal (delimiter, headers, sample table, row validation errors, transactional batch status) + Export format (`CSV` with formula-injection guard / `JSON Array` / `NDJSON`). | Preview, Validation errors, Streaming progress, Completed |
| **UI16** | **Settings & Tools** | Centered `760pt` sheet: Theme (`Dark Neon` / `Light Neon` / `System`), Density (`Compact` / `Comfortable` / `Spacious`), Privacy (`Safe CSV guard`, `Purge Drafts`), and Official Helper Toolchain status list (`ssh`, `aws`, `session-manager-plugin`, `gcloud`, `cloud-sql-proxy`, `az`, `kubectl`). | Default, Helper Installed vs Missing |

---

## 6. Component Library & Iconography

- **Icon Set**: **Lucide SVG** (`1.5–1.75px` stroke, crisp pixel alignment at `12pt`, `14pt`, `16pt`, `24pt`).
  - Core icons in use: `database`, `table-2`, `server`, `server-plus`, `cloud`, `square-terminal`, `zap`, `database-search`, `layout-panel-left`, `folder`, `chevron-down`, `chevron-right`, `plug`, `unplug`, `copy`, `trash`, `file-code`, `activity`, `settings-2`, `sun`, `moon`, `shield-check`, `shield-alert`, `circle-alert`, `info`, `close`, `layers`, `refresh-cw`, `download`.
- **Shared Components to Build in Figma**:
  1. **Activity Rail Icon Button** (`36×36pt`, default / hover / active cyan-violet-mint-amber glow / focus ring)
  2. **Command Pill (Grok Bar)** (header `340×30pt` compact variant + hero `740×50pt` variant)
  3. **Button** (`Primary Cyan`, `Outline`, `Ghost`, `Danger Crimson` × sizes `xsmall 24pt`, `small 28pt`, `medium 32pt` × states `default/hover/pressed/disabled/loading`)
  4. **Pill Selector / Toggle** (`rounded-md`, inactive surface vs active cyan selection + cyan border)
  5. **Environment Badge** (`LOCAL`, `DEV`, `STAGING`, `PROD` — symbol + text + border)
  6. **Status Pill** (`Neutral`, `Cyan`, `Violet`, `Success Mint`, `Warning Amber`, `Danger Crimson`)
  7. **Grid Cell** (`text`, `number right-aligned mono`, `NULL pill`, `selected cell cyan ring`, `modified pending cell amber indicator`, `opaque read-only`)
  8. **Diagnostic Stage Card** (`Pending`, `Running`, `Pass`, `Warn`, `Fail`, `Skip`)
  9. **State Banner** (`Neutral`, `Accent`, `Success`, `Warning`, `Danger` with optional remediation line)
  10. **Cell Inspector & Pending Changes Drawer**

---

## 7. Figma Handoff Checklist for Designer

To hand designs back to engineering for 1:1 GPUI implementation:
1. **Figma Variables** matching Section 2 token names for both `Neon Dark` and `Neon Light` modes.
2. **Component Sheet** covering all 10 shared components with all interactive & accessibility states (`hover`, `focus-visible`, `disabled`, `error`).
3. **High-Fidelity Artboards** at `1320 × 840` (and narrow `900 × 600` responsive check) for:
   - `UI01` Welcome (Grok Hero)
   - `UI08 + UI09 + UI13` Connected Workspace (Data Grid + Pending Changes + Cell Inspector + PROD variant)
   - `UI10` SQL Editor + Split Streaming Results + Destructive Confirm Banner
   - `UI03 + UI06` Connection Wizard (4 tabs + Cloud Tunnel route preview)
   - `UI04 + UI05 + UI07` Cloud Accounts + Resource Picker + 7-Stage Diagnostics Timeline
   - `UI14 + UI16` Query History & Settings/Toolchain
4. **SQL Syntax Highlighting Palette** for Tree-sitter SQL on `#10131E` / `#08090E` (keywords in Electric Cyan `#00E5FF`, strings in Neon Mint `#00F5A0`, numbers/types in Plasma Violet `#B975FF`, functions in Laser Amber `#FFC857`, comments in Muted Slate `#6D7999`).
5. **macOS App Icon (`.icns`)**: `1024×1024` macOS squircle icon in Obsidian × Electric Cyan/Plasma Violet aesthetic (no text inside icon).
