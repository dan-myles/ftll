# Home and project hub

Relative to native/crates/ftll-ui/src. All entries still block cutover.

| Rust | Blood | Coverage |
| --- | --- | --- |
| home.rs | home.blood | Partial. Shell activity, thread selection and new thread. Missing swarm and queue rows, artwork, setup and recency updates. |
| hub/mod.rs, hub/overview.rs | area_hub.blood | Partial. SubscribeHub, project workers, pause, resume, wake and chat. |
| hub/scenes.rs | hub_scenes.blood | Partial. Home and overview fixtures. |
| hub/board, hub/artifacts, hub/memory, hub/dreams, hub/automation | | Missing |
| hub/activity.rs, hub/dreams.rs, hub/keys.rs, hub/memory.rs, hub/notify.rs, hub/outbox.rs, hub/settings.rs, hub/threads.rs, hub/turn.rs, hub/workspace.rs | | Missing |

The desktop shell owns live startup, area command transport, thread selection and native view lifetime.
