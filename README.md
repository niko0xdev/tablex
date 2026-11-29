# TableX

A lightweight, local-first, cloud-native, **AI-first** database client for macOS (Apple Silicon ARM64), built in Rust with **GPUI** (`gpui-kit`) and an internal **Astryx Native** design system (Astryx "Neutral" theme).

TableX was called Database Studio up to 0.1.0. Quit Database Studio before your first launch of TableX so the snapshot includes your latest changes. TableX copies saved profiles, settings, and history from `~/Library/Application Support/dev.databasestudio.app` to `dev.tablex.app`. Changes made later in either app stay in that app. Saved passwords move from the old Keychain service on first use, and macOS may ask for access to an item the old app saved.

## Highlights

- **AI-first, with the agent you already use**: ask in plain words and a local agent CLI on your Mac (Claude Code, Codex CLI, OpenCode, Gemini CLI, Pi, or Goose, detected automatically) proposes a plan of SQL steps. TableX runs only the steps you approve: **Plan mode** by default, **Act mode** auto-runs reads, writes always open a Review dialog, and production keeps Plan mode with writes blocked. Agents see the schema only (result rows only if you opt in), never credentials, and sign in through their own CLI, so no API keys are stored. See ADR-014.

- **Native macOS ARM64 GPU UI**: Built on `gpui-kit` (GPUI + AccessKit accessibility + Tree-sitter SQL editor) with Astryx Neutral Light/Dark/System semantic tokens ([design spec](design/DESIGN_SPEC.md)). Zero Electron, zero WebView, zero React/StyleX at runtime.
- **Local-First & Private**: No product login, no SaaS backend, zero telemetry. Credentials live in macOS Keychain (`Security.framework`) or session-only zeroizing memory; non-secret profiles and settings live in `~/Library/Application Support/dev.tablex.app/state.sqlite3` (`0600`).
- **P0 Relational Engines**: SQLite (bundled), PostgreSQL 14+, and MySQL 8.x / MariaDB LTS with lossless typed values (`Decimal`, `Uuid`, `Json`, `Bytes`, `Timestamp`), metadata introspection, and bounded streaming results.
- **First-Class Multi-Cloud & Tunnel Connectivity**: Direct TLS (strict `rustls` preserving original destination DNS/SNI), SSH (`StrictHostKeyChecking=yes`), SOCKS5 (remote DNS), Kubernetes port-forward, AWS SSM & RDS IAM, GCP Cloud SQL Auth Proxy v2 & IAP+SSH, and Azure Bastion+SSH & Entra ID DB tokens.
- **Safety by Default**: Production profiles default to enforced read-only mode, omit SQL text from query history, display a persistent production indicator, stage grid edits client-side with parameterized SQL preview and NULL-safe optimistic concurrency checks, and never bind `Cmd+S` to commit DB changes.

## Quick Start

```bash
# Run full workspace tests
cargo test --workspace

# Run non-GUI self-check (local state, helper detection)
cargo run --package tablex -- --self-check

# Launch TableX
cargo run --package tablex

# Launch dev-only Astryx Native Design Gallery
cargo run --package ds-design-gallery

# Build signed/ad-hoc macOS ARM64 .app bundle and DMG (excludes design-gallery)
./packaging/macos/build_dmg.sh
```

## Documentation

- [M0 Reference & Compatibility Matrix](docs/reference-matrix/m0-matrix.md)
- [ADR Register](docs/adr/README.md)
- [Milestone & Acceptance Ledger](docs/LEDGER.md)
- [Operations & Troubleshooting Runbooks](docs/runbooks/README.md)
- [Agent Operating Contract](AGENTS.md)
