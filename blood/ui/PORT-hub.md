# Home and project hub

Relative to native/crates/ftll-ui/src. All entries still block cutover.

| Rust | Blood | Coverage |
| --- | --- | --- |
| home.rs | home.blood | Partial. Shell activity, thread selection and new thread. Missing swarm and queue rows, artwork, setup and recency updates. |
| hub/mod.rs, hub/overview.rs | area_hub.blood | Partial. SubscribeHub, project workers, pause, resume, wake and chat. |
| hub/scenes.rs | hub_scenes.blood | Partial. Home, overview, board and artifact fixtures. |
| hub/board | hub_board.blood | Partial. Server paging, facets, sort, task detail, status by drag or button, create task, post, reply and review actions. Missing advanced task fields and full keyboard shortcuts. |
| hub/artifacts | hub_artifacts.blood, hub_studio.blood, hub_bridge.blood | Partial. See below. |
| hub/memory, hub/dreams, hub/automation | | Missing |
| hub/activity.rs, hub/dreams.rs, hub/keys.rs, hub/memory.rs, hub/notify.rs, hub/outbox.rs, hub/settings.rs, hub/threads.rs, hub/turn.rs, hub/workspace.rs | | Missing |

The desktop shell owns live startup, area command transport, thread selection and native view lifetime.

Listing, inline text, document comments
and explicit HTML opening use the area transport. The injected script is the
existing window.ftll API required by artifact documents. Authority stays in Blood.
Host mounting, wakeup and teardown require the shell integration. Missing static
previews, sharing, versions, CDN consent, annotation tools and store invalidations.
