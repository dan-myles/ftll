# Testkit

| ftll-testkit | Blood | Coverage |
|---|---|---|
| Cargo.toml | package.blood | Development helpers |
| src/lib.rs | scripted.blood, credentials.blood, barriers.blood, client.blood, mcp.blood | Scripted backend, credential store, child and shell events, delays, title and credential barriers, MCP over loopback, link handshake, commands and subscriptions |
| src/fleet.rs | Integration unit | Fleet processes, enrollment, restarts and log subscriptions |

The integration unit owns the in-process Daemon, FakeRestarter and satellite loadout
helpers in src/lib.rs. Scripted MCP calls take a loopback port and secret.

Provide PoolTasks and pass a shared mutex around Script to Scripted. Release
each extra handle with release_script. Script.hold arms the next GenerateTitle,
WriteTitle or Problems operation. Gate.wait signals arrival and Gate.release
lets the operation continue. Both waits have a 60-second ceiling.

The client borrows its stream. Use next_item or next_stream for the 60-second
default, next_item_within or next_stream_within for a custom duration, and
try_next_stream_within for an optional notification. A timeout preserves any
partial frame. The caller owns the stream and closes it after the last operation.
Reset closes the socket without a graceful goodbye.
