# Construct loadouts

Register subject(), catalog_subject() and executor_subject(). The descriptors
carry the Rust config, catalog and executor migrations.

| Rust | Blood | Remaining |
| --- | --- | --- |
| loadout/store.rs, catalog/store.rs, executor/store.rs | config.blood, catalog.blood, executor.blood | projections and commands |
| loadout/seal.rs | ftll.vaults | legacy migration |
| loadout/mod.rs, resolve.rs, import.rs, mcp.rs, push.rs | missing | resolution, import, commands and push |
| catalog/mod.rs, client.rs, gateway.rs, secrets.rs | missing | catalog, tools and gateway |
| executor/mod.rs, apps.rs, proxy.rs, supervise.rs | missing | commands and process management |
