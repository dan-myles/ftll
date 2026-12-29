# Issues

Use serve_work(dir,work,live) for owner commands and jobs. Provide Mirrors(dir,caller) using the linked thread for tools and None for owner commands and jobs. Provide LocalVault(dir) and Workers(dir).

- feedback/mod.rs → file.blood, command.blood and read.blood. The original tables and receipts are used. New issue notifications include only the issue number. Reports and comments go through scrub.blood (scrub.rs). registry.blood resolves project, machine and reporter from mirrors. Legacy, locked or unsupported secret stores fail closed.
- feedback/command.rs → command.blood. Board task bodies quote private fields as untrusted JSON. The title uses only the issue number. Missing repair of legacy separate Board receipts.
- feedback/tool.rs → tool.blood. Report, search, comment, workaround, triage and merge. Wire tool_at before generic command dispatch. Caller identity never comes from the arguments. Reporter metadata still lacks machine health, captain and current git revision.
- feedback/cleanup.rs → cleanup.blood, decision.blood and registry.blood. Collect entries for the queue and route owner answers to answer. Reserve capacity and persist a one-worker launch in the same transaction. The swarm driver must check may_start before dispatch, then record created. Call stop on a Construct emergency stop. Reconciliation checks the worker project and exact Board review URL and branch before landing a merged task. Missing CLI and swarm hooks, full Board unblock notifications, helper-backed secret reads and batch reports. Keep the Rust driver until integrated.
