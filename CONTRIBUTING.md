# Contributing to TableX

Bug reports, documentation improvements, and patches are welcome. Use the issue tracker for reproducible problems and feature proposals. Send security reports through the route in [SECURITY.md](SECURITY.md). Follow the [Code of Conduct](CODE_OF_CONDUCT.md) in project spaces.

For a bug report, include the TableX version, macOS version, database engine and version, expected and actual behaviour, and steps to reproduce with sample data. For an agent issue, include the CLI version and TableX mode. Remove credentials, hostnames, customer data, prompts, and query results from attachments.

## Develop locally

Use a Mac (Apple silicon or Intel) with the Xcode Command Line Tools and [rustup](https://rustup.rs/). Run `cargo run --locked --package tablex` to open the app. The [agent operating contract](AGENTS.md) describes the architecture and security boundaries.

Run the checks before opening a pull request.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Use `./packaging/macos/build_dmg.sh` (supports `--arch arm64|amd64|all`, defaults to `arm64`) to build the app bundle and DMG. For changes to a user journey, include the steps and environment used to verify it. Keep changes focused and describe any limits of that verification. Contributions to the project are made under the [MIT Licence](LICENSE).
