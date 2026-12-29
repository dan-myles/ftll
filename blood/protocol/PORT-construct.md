# Construct protocol port

Paths on the left are relative to `native/crates/ftll-protocol/src`.
Blood namespaces follow the Rust module path under `ftll.protocol`.

| Rust | Blood | Coverage |
| --- | --- | --- |
| machine.rs | machine.blood, machine_tests.blood | Machine events, credentials, devices, pairing, SSH progress and health. Commands, network, registration, fleet and uplinks pending. |
| settings.rs | settings.blood, settings_schema.blood, settings_tests.blood | All 54 definitions and 21 pages, search, commands, override chain and machine projection. Validation, device loading and usage replies pending. |
