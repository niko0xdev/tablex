# TableX

**A free, local-first database client for Mac, with an agent built into the SQL workflow.**

Browse tables, edit data, and run SQL against PostgreSQL, MySQL, MariaDB, and SQLite. Ask a question in the app, review the SQL plan, and choose which steps to run.

[Download for macOS](https://github.com/niko0xdev/tablex/releases/latest) · [Features](#features) · [Try it with SQLite](#try-it-with-sqlite) · [Documentation](docs/README.md) · [Build from source](#build-from-source)

![TableX showing two proposed SQL steps and the Run step button on a sample database](design/previews/04-thread-plan.jpg)

## Features

- **Database engines & data grid**: PostgreSQL, MySQL, MariaDB, and bundled SQLite with a virtualized data grid, server-side pagination, staged pending edits with optimistic concurrency checks, streaming CSV/JSON export, and transactional CSV import.
- **SQL editor & Record trace**: Tree-sitter SQL editor (`⌘↩` runs the current statement, `⇧⌘↩` runs the full buffer, `⌘S` saves local drafts only and never commits), query history, and **Record trace** for key/foreign-key investigation with redacted Markdown evidence export.
- **Connections & cloud helpers**: Direct connections with strict TLS verification and original hostname SNI, SSH and SOCKS5 tunnels, Kubernetes port-forward, and official CLI helpers for AWS RDS/SSM, GCP Cloud SQL Auth Proxy/IAP, and Azure Flexible Server/Bastion.
- **Safety & privacy**: Local-first state under `~/Library/Application Support/dev.tablex.app`, credentials stored in macOS Keychain (never plaintext), and Production profiles that default to read-only with a persistent indicator and query text omitted from history by default.
- **Built-in local agent workflow**: Plan and Act modes with Claude Code, Codex CLI, OpenCode, Gemini CLI, Pi, or Goose — schema-only planning by default and mandatory review before writes.

## Install

Requires **macOS 14 or later** on **Apple Silicon (`arm64`)** or **Intel (`amd64`)**. Releases starting with `v0.1.6` are signed with an Apple Developer ID, notarized by Apple, and stapled for macOS Gatekeeper.

### Homebrew

```sh
brew install --cask niko0xdev/tap/tablex
```

### Manual download

Download the matching DMG and `.sha256` file from [GitHub Releases](https://github.com/niko0xdev/tablex/releases/latest):

| Mac architecture | Download |
|---|---|
| Apple Silicon (`arm64`) | `TableX-<version>-arm64.dmg` + `.sha256` |
| Intel (`amd64`) | `TableX-<version>-amd64.dmg` + `.sha256` |

With both files in the same directory, verify the download checksum before opening the DMG:

```sh
shasum -a 256 -c TableX-<version>-arm64.dmg.sha256   # Apple Silicon
shasum -a 256 -c TableX-<version>-amd64.dmg.sha256   # Intel
```

Open the verified DMG and drag **TableX** to **Applications**. See the release notes for each build's exact SHA-256 checksums and signing status.

If you used Database Studio 0.1.0, quit it before opening TableX for the first time. TableX copies its saved profiles, settings, and history. macOS may ask for permission to move saved passwords to the new Keychain service.

## Try it with SQLite

Create a disposable database in Terminal.

```sh
demo_dir="$(mktemp -d)"
sqlite3 "$demo_dir/orders.sqlite" <<'SQL'
CREATE TABLE orders (id INTEGER PRIMARY KEY, region TEXT, amount INTEGER);
INSERT INTO orders (region, amount) VALUES
  ('London', 120), ('London', 80), ('Manchester', 150);
SQL
printf '%s\n' "$demo_dir/orders.sqlite"
```

1. Add a SQLite connection in TableX, enter the printed file path, and connect.
2. Open the SQL editor and run `SELECT region, SUM(amount) FROM orders GROUP BY region;`.
3. To try the agent, install and sign in to a supported CLI, select it under **Settings › AI & agents**, and open a chat for the connection.
4. Ask “What is the total order amount by region?” Review the plan and choose **Run step**.

## How the agent works

TableX uses a supported agent CLI installed on your Mac. It can detect Claude Code, Codex CLI, OpenCode, Gemini CLI, Pi, and Goose. You can use the database client without an agent or a TableX account. Your agent provider may process prompts remotely and charge for usage.

![TableX architecture showing the Mac app, local agent CLI, model provider, and database connections](docs/diagrams/agent-architecture.svg)

The agent receives the question and schema context by default. TableX includes result rows only when you opt in and keeps saved database credentials in macOS Keychain. In Plan mode, you approve SQL steps before execution. Act mode can run reads automatically. Writes go through a review dialog, and the agent runs in Plan mode with writes blocked on profiles marked Production. Follow the [local agent guide](docs/using-local-agents.md) for setup, practice queries, and write review. See the [architecture diagrams](docs/architecture/local-agent.md) for process boundaries and data flow.

[![Buy me a coffee – sponsor TableX](docs/donations/sponsor.png)](SPONSOR.md)

## Build from source

On a Mac (Apple silicon or Intel), install the Xcode Command Line Tools and [rustup](https://rustup.rs/). The repository pins the Rust toolchain and both macOS targets.

```sh
cargo run --locked --package tablex
cargo test --workspace --locked
./packaging/macos/build_dmg.sh --arch arm64   # or amd64 / all
```

See [Contributing](CONTRIBUTING.md) for the full checks and packaging command, [Security](SECURITY.md) for private reporting, and the [runbooks](docs/runbooks/README.md) for connection and migration troubleshooting.

TableX is released under the [MIT Licence](LICENSE). See [third-party notices](THIRD_PARTY_NOTICES.md) for bundled assets.
