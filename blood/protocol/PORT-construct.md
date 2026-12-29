# Construct protocol port

Paths on the left are relative to `native/crates/ftll-protocol/src`.
Blood namespaces follow the Rust module path under `ftll.protocol`.

| Rust | Blood | Coverage |
| --- | --- | --- |
| machine.rs | machine.blood, machine_tests.blood | Machine events, credentials, devices, pairing, SSH progress and health. Commands, network, registration, fleet and uplinks pending. |
| settings.rs | settings.blood, settings_schema.blood, settings_tests.blood | All 54 definitions and 21 pages, search, commands, override chain and machine projection. Validation, device loading and usage replies pending. |
| provider.rs | provider.blood, provider_serde_tests.blood | Catalog, sign-in, validation and routing. Optional flags use None for false. The question condition uses a vector and still needs the two-element length check. |
| config.rs | config.blood, config_validation.blood, config_tests.blood, config_serde_tests.blood | Wire records, loadout validation, redaction and assignment ranks. Reference interpolation, route specs and pattern matching pending. |
