# Construct loadouts

Register subject(), catalog_subject() and executor_subject(). The descriptors
carry the Rust config, catalog and executor migrations.

| Rust | Blood | Remaining |
| --- | --- | --- |
| loadout/store.rs, catalog/store.rs, executor/store.rs | config.blood, catalog.blood, executor.blood | machine state and Executor runtime |
| loadout/seal.rs | ftll.vaults | legacy migration |
| loadout/mod.rs, resolve.rs, mcp.rs | commands.blood, read.blood, edit.blood, resolve.blood | live retries and CLI registration |
| loadout/push.rs | plan.blood, push.blood, serve.blood | background retry |
| loadout/import.rs | missing | source scans |
| catalog/mod.rs, client.rs, gateway.rs, secrets.rs | catalog.blood, client.blood list exposures and test local MCP entries | HTTP, gateway and publishing |
| executor/mod.rs, apps.rs, proxy.rs, supervise.rs | executor.blood supplies the built-in | commands and process management |
