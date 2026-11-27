# Database Studio — Agent Operating Contract

This repository implements **Database Studio**, a local-first, cloud-native macOS database client built in Rust with GPUI (`gpui-kit`) and an internal **Astryx Native** design system.

## Single Source of Truth

- Read [docs/reference-matrix/m0-matrix.md](docs/reference-matrix/m0-matrix.md), [docs/LEDGER.md](docs/LEDGER.md), and [docs/adr/README.md](docs/adr/README.md) before modifying architecture, dependencies, security boundaries, or UI tokens.

## Non-Negotiable Rules

1. **Architecture boundaries**:
   - `crates/domain` MUST NOT depend on GPUI, cloud SDKs, or SQL drivers.
   - No SQL execution inside GPUI rendering callbacks.
   - `crates/design-gallery` and test fixtures MUST NOT ship in the production `.app` bundle.
2. **Security & privacy**:
   - Never persist plaintext secrets in SQLite, JSON drafts, logs, crash reports, or argv.
   - Use macOS Keychain (`crates/credential-store`) with opaque profile-scoped references; never fall back to plaintext on Keychain failure.
   - Strict TLS (certificate chain + original destination hostname SNI) by default; never silently bypass TLS or SSH `known_hosts` verification.
   - Never interpolate shell strings when invoking external helpers (`aws`, `session-manager-plugin`, `gcloud`, `cloud-sql-proxy`, `az`, `kubectl`, `ssh`); always pass explicit argument arrays and allowlisted environment variables.
   - Never auto-retry writes or unknown commits (`TransactionUnknown`).
   - Production profiles default to read-only and display a persistent production indicator across all tabs and dialogs.
3. **Truthfulness & evidence**:
   - Never fabricate connections, row counts, TLS verification states, or cloud reachability.
   - Never mark a task done based only on compilation or mocked UI.
   - Record concrete verification commands and results in [docs/LEDGER.md](docs/LEDGER.md).
4. **UI & accessibility**:
   - All feature styling goes through `crates/design-system` semantic tokens (Light/Dark/System).
   - Never bind `Cmd+S` to commit database changes (`Cmd+S` saves drafts only).
   - Never rely on color alone for environment or connection status.
5. **Quality gates**:
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
