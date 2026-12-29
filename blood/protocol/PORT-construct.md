# Construct protocol port

Paths on the left are relative to `native/crates/ftll-protocol/src`.
Blood namespaces follow the Rust module path under `ftll.protocol`.

| Rust | Blood | Coverage |
| --- | --- | --- |
| machine.rs | machine.blood, machine_tests.blood | Machine events, credentials, devices, pairing, SSH progress and health. Commands, network, registration and uplink notices included. Fleet included. Uplinks pending. |
| settings.rs | settings.blood, settings_schema.blood, settings_validation.blood, settings_tests.blood | All 54 definitions and 21 pages, search, commands, override chain and machine projection. Validation, device loading and usage replies included. |
| provider.rs | provider.blood, provider_serde_tests.blood | Catalog, sign-in, validation and routing. Optional flags use None for false. Question conditions use the two-element Pair codec. |
| config.rs | config.blood, config_validation.blood, config_helpers.blood, config_tests.blood, config_serde_tests.blood | Wire records, loadout validation, redaction and assignment ranks. Reference interpolation, route specs and pattern matching included. |
| hub/mod.rs | hub.blood | Wire types. Includes command and record helpers. |
| hub/project.rs | hub_project.blood | Wire types including Hubs. Includes command and record helpers. |
| hub/inbox.rs | hub_inbox.blood | Wire types. Includes command and record helpers. |
| hub/memory.rs | hub_memory.blood | Wire types. Includes command and record helpers. |
| hub/board.rs | hub_board.blood | Wire types. Includes command and record helpers. |
| hub/artifact.rs | hub_artifact.blood, hub_artifact_text.blood | MIME sniffing, Markdown quote offsets and wire types. |
| hub/dream.rs | hub_dream.blood | Wire types. Includes command and record helpers. |
| captain.rs | captain.blood, captain_serde_tests.blood | Wire types and Rust examples. Domain helpers tracked separately. |
| swarm.rs | swarm.blood, swarm_serde_tests.blood | Batch validation, launch expansion, rollups and wire examples. |
| automation.rs | automation.blood, automation_validation.blood, automation_serde_tests.blood | Schedule and action validation, webhook expansion, repository restrictions and wire examples. Using swarm planning for batch limits. |
| executor.rs | executor.blood, executor_serde_tests.blood | Wire types and Rust examples. Domain helpers tracked separately. |
| setup.rs | setup.blood, setup_serde_tests.blood | Wire types and Rust examples. Domain helpers tracked separately. |
| fleet.rs | fleet.blood, fleet_helpers.blood, fleet_serde_tests.blood, fleet_Input_serde_tests.blood | Labels, duties, version comparisons, input framing and wire examples. |
| catalog.rs | catalog.blood, catalog_serde_tests.blood | Wire types and Rust examples. Domain helpers tracked separately. |
| backup.rs | backup.blood, backup_serde_tests.blood | Wire types and Rust examples. Domain helpers tracked separately. |
| feedback.rs | feedback.blood, feedback_serde_tests.blood | Wire types and Rust examples. Domain helpers tracked separately. |
| chief.rs | chief.blood, chief_serde_tests.blood | Wire types and Rust examples. Domain helpers tracked separately. |
| credential.rs | credential.blood, credential_validation.blood, credential_serde_tests.blood | Account and endpoint validation, redacted values and Rust-compatible push hashes. |
| provision.rs | provision.blood, provision_serde_tests.blood | Wire types and Rust examples. Domain helpers tracked separately. |
| secret.rs | secret.blood, secret_serde_tests.blood | Wire types and Rust examples. Domain helpers tracked separately. |
| autopilot.rs | autopilot.blood, autopilot_Step_serde_tests.blood, autopilot_serde_tests.blood | Commands, replies and responses. Lease and Step use the shared RepoKey. |
| flows.rs | flows.blood | Link rates, peers, labels and flow queries. |
| canvas.rs | canvas.blood, canvas_serde_tests.blood | Wire types and Rust examples. Domain helpers tracked separately. |
| placement.rs | placement.blood, placement_target.blood, placement_serde_tests.blood | Routing for Command and CoreCommand, and delivery records. |
| hub/outbox.rs | hub_outbox.blood | Policy, times, levels, held notifications. Ask validation, Notice and policy decisions included. |
