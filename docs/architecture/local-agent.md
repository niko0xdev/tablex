# Local agent architecture

TableX delegates SQL proposal generation to a CLI process on the Mac. The desktop application owns the database connection, classifies the proposed SQL, applies the step policy, and executes allowed steps through the query engine. An agent provider can independently process the prompt off-device.

## Process and trust boundaries

![TableX connects its Ask workspace to a local CLI while the query engine owns Keychain access and the SQLite or server connection](../diagrams/agent-architecture.svg)

[Open the standalone architecture diagram](../diagrams/agent-architecture.html)

| Boundary | Responsibility |
| --- | --- |
| TableX desktop process | Selects the chat and connection, assembles prompt context, invokes the CLI, validates the reply, and displays step and review state. |
| CLI subprocess | Runs the installed executable with the configured model and returns text for TableX to parse. CLI sign-in and provider calls belong to the CLI. |
| Database session | TableX uses the configured driver and transport. SQLite runs against a file. Server engines use their configured route and TLS settings. |
| Credential storage | Saved database secrets are referenced by connection profiles and read through macOS Keychain as needed. TableX omits those database secrets from prompt context. |

The CLI launcher uses explicit arguments, an allowlisted environment, an isolated working directory, and bounded runtime and output. Controls for tool use, user configuration, extensions, and MCP differ by executable and version. The [hardening notes](../agent-launch-hardening.md) describe the observed behaviour and remaining limits for each CLI. The working directory separates files. Operating-system sandboxing depends on the individual CLI's controls.

## One read in Plan mode

![Sequence from user question to CLI plan, user approval, SQL execution, returned rows, and an optional CLI summary](../diagrams/agent-sequence.svg)

[Open the sequence and explore execution policies](../diagrams/agent-sequence.html)

1. **Collect context.** TableX starts with cached metadata. With an active connection it can enrich that context with schema discovery. The planning prompt caps the displayed number of tables, columns, and previous conversation entries.
2. **Request and parse a plan.** The CLI receives the planning prompt and any matching built-in skills. TableX parses the structured reply and classifies SQL itself. The classification feeds the step policy with the mode, environment, and read-only flag.
3. **Run allowed SQL.** The UI shows each step and its policy. Plan reads wait for the user, Act can run reads automatically, and writable non-production changes go to a review dialog. Production forces Plan mode and blocks agent writes. Execution still requires an active connection and follows the connection's settings.
4. **Show results.** The query result appears in TableX. If row sharing is enabled and the plan has finished, TableX can ask the CLI to summarise a bounded sample from completed steps.

## Inspect implementation

| Concern | Source |
| --- | --- |
| Detection and executable launch | [`detect.rs`](../../crates/agent/src/detect.rs), [`run.rs`](../../crates/agent/src/run.rs) |
| Planning, repair, and summary data sent to the CLI | [`prompt.rs`](../../crates/agent/src/prompt.rs), [`skills.rs`](../../crates/agent/src/skills.rs) |
| Plan parsing, access classification, and step policy | [`plan.rs`](../../crates/agent/src/plan.rs) |
| Chat state, write review, and summary dispatch | [`agent_ops.rs`](../../crates/desktop-ui/src/shell/agent_ops.rs) |
| Connection lifecycle and SQL execution | [`orchestrator.rs`](../../crates/engine/src/orchestrator.rs), [`query.rs`](../../crates/engine/src/query.rs) |

See [ADR-014](../adr/README.md) for the design decision and the [user guide](../using-local-agents.md) for an executable SQLite example.

## Maintain the diagrams

The HTML files in [`docs/diagrams`](../diagrams/) are the editable sources. They use the [Diagram Design](https://github.com/cathrynlavery/diagram-design) architecture and sequence layouts and the [Aurora light tokens](../../design/DESIGN_SPEC.md#4-tokens-aurora). The figures work offline with installed TableX font families where available and system font fallbacks elsewhere.

After editing a figure, run Diagram Design's `self_check.py` and `verify_geometry.py` on its HTML, and use `export_svg.py --system-fonts` to refresh the matching SVG embedded in GitHub Markdown.
