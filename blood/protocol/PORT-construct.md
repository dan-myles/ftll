# Construct protocol port

Paths on the left are relative to `native/crates/ftll-protocol/src`.
Blood namespaces follow the Rust module path under `ftll.protocol`.

| Rust | Blood | Coverage |
| --- | --- | --- |
| machine.rs | machine.blood, machine_uplink.blood, machine_tests.blood, machine_Uplink_serde_tests.blood | Machine events, credentials, devices, pairing, SSH progress and health. Commands, network, registration and uplink notices included. Fleet, SSH target validation and all 16 uplinks included. |
| settings.rs | settings.blood, settings_schema.blood, settings_validation.blood, settings_tests.blood | All 54 definitions and 21 pages, search, commands, override chain and machine projection. Validation, device loading and usage replies included. |
| provider.rs | provider.blood, provider_serde_tests.blood | Catalog, sign-in, validation and routing. Optional flags use None for false. Question conditions use the two-element Pair codec. |
| config.rs | config.blood, config_validation.blood, config_helpers.blood, config_tests.blood, config_serde_tests.blood | Wire records, loadout validation, redaction and assignment ranks. Reference interpolation, route specs and pattern matching included. |
| hub/mod.rs | hub.blood | Hub commands, project routing and events. |
| hub/project.rs | hub_project.blood | Hubs, project policies, overrides, limits and fallback models. |
| hub/inbox.rs | hub_inbox.blood | Inbox events, human activity and wake message parsing. |
| hub/memory.rs | hub_memory.blood | File revisions, request matching, read and write commands. |
| hub/board.rs | hub_board.blood | Tasks, posts, board queries and events. |
| hub/artifact.rs | hub_artifact.blood, hub_artifact_text.blood | MIME sniffing, Markdown quote offsets and wire types. |
| hub/dream.rs | hub_dream.blood | Dream schedule validation, commands and replies. |
| captain.rs | captain.blood, captain_serde_tests.blood | Captain placement, drive path validation and changes to repositories. |
| swarm.rs | swarm.blood, swarm_serde_tests.blood | Batch validation, launch expansion, rollups and wire examples. |
| automation.rs | automation.blood, automation_validation.blood, automation_serde_tests.blood | Schedule and action validation, webhook expansion, repository restrictions and wire examples. Using swarm planning for batch limits. |
| executor.rs | executor.blood, executor_serde_tests.blood | Modes, MCP header validation and JSON-RPC errors. |
| setup.rs | setup.blood, setup_serde_tests.blood | Onboarding, progress, machine routing and checks. |
| fleet.rs | fleet.blood, fleet_helpers.blood, fleet_serde_tests.blood, fleet_Input_serde_tests.blood | Labels, duties, version comparisons, input framing and wire examples. |
| catalog.rs | catalog.blood, catalog_serde_tests.blood | Exposed tools, commands, replies and events. |
| backup.rs | backup.blood, backup_serde_tests.blood | Archive status, retention records and commands. |
| feedback.rs | feedback.blood, feedback_serde_tests.blood | Reports, issue queries, triage, tag and comment validation. |
| chief.rs | chief.blood, chief_serde_tests.blood | Activity, presence, errands and command validation. |
| credential.rs | credential.blood, credential_validation.blood, credential_serde_tests.blood | Account and endpoint validation, redacted values and Rust-compatible push hashes. |
| provision.rs | provision.blood, provision_serde_tests.blood | Provisioning commands, redaction, status and replies. |
| secret.rs | secret.blood, secret_serde_tests.blood | Store and scope validation, environment, redaction and scrubbing. |
| autopilot.rs | autopilot.blood, autopilot_Step_serde_tests.blood, autopilot_serde_tests.blood | Commands, replies and responses. Lease and Step use the shared RepoKey. |
| flows.rs | flows.blood | Link rates, peers, labels and flow queries. |
| canvas.rs | canvas.blood, canvas_serde_tests.blood | Document folding, node validation, bindings and unknown wire values. ValueWire is internal to the Value codec. |
| placement.rs | placement.blood, placement_target.blood, placement_serde_tests.blood | Routing for Command and CoreCommand, and delivery records. |
| hub/outbox.rs | hub_outbox.blood | Policy, times, levels, held notifications. Ask validation, Notice and policy decisions included. |

## Wire checks

The `*_serde_tests.blood` files contain 383 JSON examples from an external Rust program
using the reference crate. Blood decodes each example and compares its encoded bytes
with the original. The set includes 185 commands, 78 replies and 59 events. The other
61 examples cover uplinks, notices, responses, credential pushes, device commands,
Autopilot steps, Fleet inputs and Canvas updates.

Use `ftll.protocol.encode` and `decode` for lines. Use `Command.target()` to route a
request. Machine uplinks use `machine.Uplink.Request(machine.Request)` or
`machine.Uplink.Credential(credential.Uplink)`. Settings defaults are JSON values
on `Def.default_value`. Use `settings.defs()` and `Values.resolve` for lookup.

For flags and counters that Rust omits when false or zero, construct the optional
field as `None` for that default. The Blood derive writes explicit `Some(false)`
and `Some(0)` as supplied. Credential values have redacted Show implementations.
The Blood string storage does not guarantee Rust's zeroization on drop.
