# Testkit

| ftll-testkit | Blood | Coverage |
|---|---|---|
| Cargo.toml | package.blood | Development helpers |
| src/lib.rs | scripted.blood, credentials.blood, client.blood, mcp.blood | Scripted backend, credential store, child and shell events, delays, MCP over loopback, link handshake, command and subscription helpers. |
| src/fleet.rs | Pending satellite and construct launchers | Fleet processes, enrollment, restarts and log subscriptions |

The in-process Daemon, FakeRestarter and satellite loadout helpers in src/lib.rs
need satellite management and orchestration. Scripted MCP calls take a loopback port and secret.
The client borrows its stream for each operation. The caller owns the stream
and closes it after the last operation. The Rust barriers and exact subscription deadlines still need equivalents. Reset closes the socket without a graceful goodbye.
