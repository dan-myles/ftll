# Automations

- scheduler/schedule.rs → calendar.blood uses the system TZif database. The host provides its zone name.
- scheduler/mod.rs → subject.blood and command.blood register the original migration, commands and job. Runtime.validate must check project, thread, captain and machine membership against the mirrors. Hooks must seal with the loadout key and compare in constant time. Clear secrets never enter receipts.
- scheduler/fire.rs → fire.blood and events.blood. Run the automations job on startup, wake and due time. Runtime.deliver must route with the supplied id, replay receipts and return Unknown for an uncertain send. Created means the next step briefs that thread. on_change runs in the Board or issue writer's transaction. Publish mirror records in log order. Threads.resolve reads the source mirror.
- scheduler/hook.rs → webhook in events.blood expects a bounded POST and a stable delivery id or a fresh random id from the host.
- Missing host adapters, timer tool (scheduler/tool.rs), subscription projection, HTTP listener, feed initialization, retention, batch and swarm delivery, and sealed replay of rotated secrets. Do not switch off the Rust driver yet.
