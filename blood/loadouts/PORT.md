# Construct loadouts

Register subject(), catalog_subject() and executor_subject(). The descriptors
carry the Rust config, catalog and executor migrations.

| Rust | Blood | Remaining |
| --- | --- | --- |
| loadout/store.rs, catalog/store.rs, executor/store.rs | config.blood, catalog.blood, executor.blood | |
| loadout/seal.rs | ftll.vaults | |
| loadout/mod.rs, resolve.rs, mcp.rs | commands.blood, read.blood, edit.blood, resolve.blood | |
| loadout/push.rs | plan.blood, push.blood, serve.blood, retry.blood | Only validated Deadbolt reference counts are published |
| loadout/import.rs | ftll.imports | see imports PORT.md |
| catalog/mod.rs, client.rs, gateway.rs, secrets.rs | catalog.blood, ftll.gateway | see gateway PORT.md |
| executor/mod.rs, apps.rs, proxy.rs, supervise.rs | executor.blood and ftll.gateway | see gateway PORT.md |
