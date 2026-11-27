# M0 Reference & Compatibility Matrix

**Verified date:** 2026-11-27  
**Baseline host:** macOS 26.5.1 (Build 25F80), Apple Silicon `arm64` (Apple M1 Pro, 16 GiB RAM)  
**Toolchain:** `rustc 1.100.0 (0ef1bc386 2026-11-09)`, Apple clang `21.0.0`, Rust Edition `2024` (upgraded from 1.94.1 during M0 because `gpui-pre 0.3.14` requires stable `std::hint::cold_path`)

## Pinned Upstream Design & UI References

| Reference | Repository | Branch | Pinned Commit | License | Usage |
|---|---|---|---|---|---|
| Astryx Design System | `meta/astryx` | `main` | `00417ea53de4` | MIT | Visual/token/accessibility reference; internal Rust port only (no React/StyleX at runtime) |
| GPUI Kit / GPUI Component | `longbridge/gpui-kit` | `main` | `b7b66f5a1613` | Apache-2.0 | Desktop UI framework (`gpui-kit 0.11.0`, re-exporting `gpui-pre 0.3.14`, `gpui-base`, `gpui-component`, `gpui-kit-assets`) |
| Zed / GPUI | `zed-industries/zed` | `main` | `ed8dc1b6ca11` | Apache-2.0 (gpui) | Reference GPUI runtime |

## Crate Compatibility & License Matrix

| Crate | Version | MSRV | License | Role |
|---|---|---|---|---|
| `gpui-kit` | `0.11.0` | 1.85+ | Apache-2.0 | Native GPU UI, AccessKit, virtual tables, code editor, themes, headless test harness |
| `tokio` | `1.54.1` | 1.85 | MIT | Multi-threaded async runtime & blocking pool |
| `tokio-postgres` | `0.7.18` | 1.85 | MIT OR Apache-2.0 | PostgreSQL async driver & protocol cancel |
| `tokio-postgres-rustls` | `0.14.0` | 1.85 | MIT | Strict rustls TLS connector for PostgreSQL |
| `rusqlite` | `0.43.0` (`bundled`) | 1.89 | MIT | SQLite driver + local state repository |
| `mysql_async` | `0.37.1` | 1.85 | MIT OR Apache-2.0 | MySQL / MariaDB async driver with TLS |
| `rustls` | `0.23.46` | 1.85 | Apache-2.0 OR ISC OR MIT | Strict TLS verification & custom CA support |
| `rustls-native-certs` | `0.8.5` | 1.71 | Apache-2.0 OR ISC OR MIT | macOS system trust store roots |
| `rustls-pemfile` | `2.2.0` | 1.71 | Apache-2.0 OR ISC OR MIT | Custom CA PEM parsing |
| `russh` | `0.65.4` | 1.89 | Apache-2.0 | Native SSH transport & host-key verification |
| `tokio-socks` | `0.5.3` | 1.71 | MIT | SOCKS5 transport with remote DNS |
| `security-framework` | `3.7.0` | 1.85 | MIT OR Apache-2.0 | macOS Keychain Services integration |
| `zeroize` | `1.9.2` | 1.85 | Apache-2.0 OR MIT | Best-effort secret memory zeroization |
| `sqlparser` | `0.64.0` | 1.85 | Apache-2.0 | Supplemental dialect-aware SQL analysis |
| `csv` | `1.4.0` | 1.73 | Unlicense/MIT | Streaming CSV import/export |
| `rust_decimal` | `1.43.0` | 1.67.1 | MIT | Arbitrary precision decimal without f64 loss |
| `reqwest` | `0.13.5` | 1.85 | MIT OR Apache-2.0 | Cloud REST / OAuth / token exchange over rustls |
| `sha2` / `hmac` | `0.11` / `0.13` | 1.88 | MIT OR Apache-2.0 | AWS SigV4 RDS IAM signing & helper SHA-256 verification |
| `tracing` / `tracing-appender` | `0.1.44` / `0.2.5` | 1.65 | MIT | Structured redacted rotating local logs |
| `rfd` | `0.18.0` | 1.92 | MIT | Native macOS file open/save dialogs |

## Local Host Tool Audit (2026-11-27)

| Tool | Status | Path / Notes |
|---|---|---|
| `sqlite3` | Available | `/Users/niko/Library/Android/sdk/platform-tools/sqlite3` |
| `psql` / `pg_ctl` | Available | `/opt/homebrew/opt/libpq/bin/` (client tools) |
| `podman` | Available | `/opt/homebrew/bin/podman` (VM configured, stopped) |
| `ssh` | Available | `/usr/bin/ssh` |
| `aws` | Available | `/usr/local/bin/aws` |
| `session-manager-plugin` | Available | `/Users/niko/.local/bin/session-manager-plugin` |
| `gcloud` | Available | `/Users/niko/Downloads/google-cloud-sdk/bin/gcloud` |
| `az` | Available | `/opt/homebrew/bin/az` |
| `cloud-sql-proxy` | Not installed locally | Supported via official helper detection & guided install |
| `kubectl` | Not installed locally | Supported via official helper detection & kubeconfig parsing |
| `postgres` / `mysqld` / `mariadbd` | Not installed locally | Live integration tests run when `TEST_POSTGRES_URL` / `TEST_MYSQL_URL` or container services are supplied; SQLite live integration runs unconditionally |

## Supported Engine & Capability Matrix

| Capability | SQLite (bundled 3.x) | PostgreSQL (14+) | MySQL 8.x / MariaDB LTS |
|---|---|---|---|
| Direct / Local | Local file (`open`/`create`, RO/RW) | TCP + strict TLS | TCP + strict TLS |
| Tunnel (SSH/SOCKS5/Kube/Cloud) | N/A | Supported (preserves original DNS for TLS/SNI) | Supported (preserves original DNS for TLS/SNI) |
| Read-Only Enforcement | Enforced (`SQLITE_OPEN_READ_ONLY` + authorizer) | Enforced (`SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY` + server role) | Enforced (`SET SESSION TRANSACTION READ ONLY` + server role) |
| Query Cancellation | Real (`sqlite3_interrupt`) | Real (protocol `CancelToken`) | Best-effort (`KILL QUERY` on side connection; truthful `Unknown` fallback) |
| Transactional DDL | Supported | Supported | Implicit commit warning displayed |
| IAM / Entra Auth | N/A | AWS RDS IAM (SigV4), GCP Cloud SQL IAM, Azure Entra PostgreSQL | AWS RDS IAM (SigV4), GCP Cloud SQL IAM, Azure Entra (gated by engine config) |
| Row Identity for Safe Edits | Primary key or verified `rowid` (non-`WITHOUT ROWID`) | Primary key or non-null unique key | Primary key or non-null unique key |
