# Open-source release

## Prepare the release candidate

1. Review the source, Git history, commit author metadata, screenshots, and fixture data. Review GitHub issues, pull requests, release assets, Actions logs, and build artefacts before changing visibility. Rotate any exposed credentials before publication.
2. Confirm the project name and branding (ADR-011). Use the full name **TableX for Mac** when introducing the project. Other database tools already use similar names.
3. Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, and `cargo audit`. Record the revision and results in the ledger.
4. Install the licence generator on the trusted release Mac with `cargo install --locked --features cli --version 0.9.3 cargo-about`. Build the matching crate and bundle version with `DEVELOPER_ID_APP` and `NOTARY_KEYCHAIN_PROFILE` configured on the trusted Mac running `./packaging/macos/build_dmg.sh`. Verify the dependency licences in the bundle, the signature, the stapled ticket, and the SHA-256 file before uploading a candidate. Keep release credentials out of pull request CI.
5. Download the candidate from the release on a clean Apple silicon Mac. Verify the checksum and Gatekeeper, drag the app into Applications, and launch it. Connect to SQLite with the [README sample](../../README.md#try-it-with-sqlite). Run the manual query, ask the agent the same question, review the plan, approve a read, and confirm the result. Use disposable data to verify the write review and confirm that writes are blocked on a Production profile. Record the DMG digest, tag, macOS version, and agent CLI versions.
6. After opening the repository, enable private vulnerability reporting and configure the `main` ruleset to require pull requests and the macOS verification job. Recheck the CI result, clone the public source, and download and verify the released DMG while signed out. Repeat the desktop smoke test on the downloaded asset before posting the announcement.

## Announcement draft

**TableX for Mac is a free, open-source TablePlus alternative with an agent built into the SQL workflow.** It runs on Apple silicon and supports PostgreSQL, MySQL, MariaDB, and SQLite.

Ask a question about your database, review each SQL step, and approve what runs. TableX uses a supported agent CLI installed on your Mac. Its provider may process prompts remotely and charge for usage.

[Download the preview on GitHub](https://github.com/niko0xdev/tablex/releases) or [try it with a sample SQLite database](../../README.md#try-it-with-sqlite).

For the demo, open the README sample database, ask for the total order amount by region, show the SQL plan, and approve the read. The expected totals are London 200 and Manchester 150.
