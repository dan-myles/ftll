# Testkit

| ftll-testkit | Blood | Coverage |
|---|---|---|
| Cargo.toml | package.blood | Development helpers |
| src/lib.rs | scripted.blood, credentials.blood, client.blood | Scripted backend, credential store, client over an existing link. Outstanding scripted tool, subagent and shell fixtures, timing controls and reset. |
| src/fleet.rs | Pending satellite and construct launchers | Fleet processes, enrollment, restarts and log subscriptions |

The in-process Daemon, FakeRestarter and satellite loadout helpers in src/lib.rs
need satellite management and orchestration. MCP calls need the endpoint transport.
The client borrows its stream for each operation. The caller owns the stream
and closes it after the last operation.
