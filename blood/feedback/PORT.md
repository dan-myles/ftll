# Issues

Register issues after scheduler and before cleanup jobs. The host supplies Registry from the authenticated link, Vault.known from all vault, loadout and account values (fail if unavailable), and Cleanup from the project swarm and local mirrors.

- feedback/mod.rs → file.blood, command.blood and read.blood. The original tables and receipts are used. New issue notifications include only the issue number. Reports and user comments go through scrub.blood (scrub.rs). Agent reporters are resolved by Registry, never tool arguments.
- feedback/command.rs → command.blood. Board task bodies quote private report fields as untrusted JSON. The title uses only the issue number. Missing Board event emission and repair of legacy separate Board receipts.
- feedback/tool.rs → file and mutate(agent=true). Missing MCP registration, search response and batch report adapters.
- feedback/cleanup.rs → cleanup.blood. Cleanup.queue must persist a one-worker launch and enable the approved hub inside the supplied transaction. Do not start a process from this method. Check may_start before dispatch, then record created. Missing host adapters, activation and budget decision cards and answers, blocked-worker reconciliation and audit. Keep the Rust driver until integrated.
