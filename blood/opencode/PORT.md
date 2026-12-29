# OpenCode 2.4.6

| ftll-opencode | Blood | Coverage |
|---|---|---|
| Cargo.toml | package.blood | Blood HTTP client |
| openapi/supported-versions.txt | http.blood | Version pin |
| src/ids.rs | events.blood, http.blood | Ascending IDs and URL segment validation |
| src/http.rs | http.blood, recovery.blood | Authenticated, bounded requests, version check, history |
| src/server.rs | server.blood | Isolated process group launch and shutdown. Automatic replacement pending |
| src/sse.rs | events.blood | Blood HTTP stream parser. Library limits 1 MiB per line and 4 MiB per event |
| src/composer.rs | composer.blood | Session creation, prompt IDs, skills and file attachments. Slash command dispatch and rewind in session.blood. Model settings, skills and usage in composer.blood and credentials.blood |
| src/approvals.rs | approvals.blood, events.blood, recovery.blood | Rules, read-back, permission replies, child discovery. Form answers in session.blood |
| src/providers.rs | providers.blood, providers_tests.blood | Catalog, account actions, OAuth and command sign-in. Failure details limited to safe messages. |
| src/context.rs | session.blood | Project context, planner rules, instruction read-back |
| src/instructions.rs | instructions.blood | Discovery, bounded entries and replacement. No content cache |
| src/session_transfer.rs | transfer.blood | Export, import, conflict read-back and handoff. Brief fallback and message ID checks |
| src/requests.rs | approvals.blood, requests.blood, mapper.blood | Live approvals, forms, settlement and web method classification |
| src/lib.rs | backend.blood | Backend layer, restricted session routing and capability reporting. Supervision pending |
| src/api.rs | http.blood, session.blood | Direct HTTP and Blood services replace Rust futures |
| src/mapper.rs | mapper.blood | Live text, tool, usage, request and execution events. Recovery and specialized tool cards pending |
| src/credentials.rs | credentials.blood | Credential operations and login confirmation. Provider checks and key mirroring pending |
| src/pump.rs | events.blood, recovery.blood | Explicit stream and snapshot reads. Automatic reconnect and merge pending |

## Live check

Build with `blood build ftll.opencode.main --dev -o /tmp/ftll-o1-smoke`.
Run with an empty temporary home whose name starts with `ftll-o1-`, set HOME and
FTLL_SMOKE_HOME to it, FTLL_DATA_DIR under it, FTLL_KEYCHAIN=file and
FTLL_SMOKE_PORT to a free high loopback port. The check uses the free
opencode/big-pickle model and writes sample.txt inside the temporary home.

The check exercises the client directly. It does not establish satellite integration.
