# Database Studio — Milestone & Acceptance Ledger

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
   - Uncompressed `dist/Database Studio.app`: **34 MB** (ADR-012 note: +4 MB above initial 30 MB goal due to GPUI + bundled SQLite + Tree-sitter SQL + rustls; avoiding monolithic cloud SDKs prevented >40 MB bloat)
   - Compressed `dist/Database-Studio-arm64.dmg`: **11 MB** (`SHA-256: 7bdfe1cbc6b61e0bc3df9b06b7844cd7ee16b8a9ef8bbacfea5fba4c641f117c`)
   - Verified `dist/Database Studio.app/Contents/MacOS/design-gallery` does **not** exist.
5. **Release Binary Self-Check**: `"dist/Database Studio.app/Contents/MacOS/database-studio" --self-check` → **PASS**
   - State DB created at `~/Library/Application Support/dev.databasestudio.app/state.sqlite3` (`0600`)
   - Detected helpers: `ssh` (OpenSSH 10.2p1), `aws` (2.34.29), `session-manager-plugin` (1.2.814.0), `gcloud` (575.0.0), `az` (2.81.0); honestly reported `cloud-sql-proxy` and `kubectl` missing.

## Remaining External / Environment-Dependent Gates

- **AC04 / AC05 / AC06 live cloud tests**: Require dedicated least-privilege AWS, GCP, and Azure test environments (no production credentials were used or fabricated).
- **AC12 interactive macOS GUI QA**: Manual VoiceOver traversal, Vietnamese/CJK IME composition, and visual screenshot baseline approval on macOS desktop.
- **AC13 Developer ID signing & Apple notarization**: Scripted in `packaging/macos/build_dmg.sh`; requires setting `DEVELOPER_ID_APP` and `NOTARY_KEYCHAIN_PROFILE` in release CI.
