# Satellite core

Use namespace ftll.satellite. T3 owns transfer.blood and the other machine
modules in separate files, with a separate PORT-machine.md. Supply
transfer_subject() returning ftll.store.Subject to open_store(dir, transfer_subject()).
Call on a blocking worker under ftll.store.Sqlite and std.sys.Random.
The caller holds the data directory lock and closes the returned database.
Machine handlers take the borrowed ftll.store.Db, authenticated caller context
and typed protocol payload. Keep transfer writes in the caller's transaction.

| Rust satellite | Blood |
| --- | --- |
| src/store/schema.rs | schema.blood, schema_tests.blood |
| src/approvals/policy.rs | policy.blood, policy_tests.blood |

Missing all other core modules, command dispatch and reference checks.
