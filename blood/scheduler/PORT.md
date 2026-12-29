# Automations

- scheduler/schedule.rs → calendar.blood and read.blood. System TZif rules, preview, local timezone, projected schedules and recent fires. Provide DreamCalendar around the Construct to use the same fixed-time rules for nightly work.
- scheduler/mod.rs → subject.blood and command.blood. Wire serve_work(dir,work,live), snapshot(db,dir,hook_base) and the automations job on startup, wake and due time. Hook secrets use the config key, including sealed receipts for rotation.
- scheduler/fire.rs → events.blood, fire.blood and delivery.blood. Publish mirror records in log order. Call on_change inside Board and issue transactions. Swarm inbox writes, batch launches and satellite queue entries share the fire transaction. The Construct outbox pump must run. The scheduler checks the existing receipt before placement. Retry transport failures under the same id. Only a confirmed busy refusal advances the send attempt. Missing receipts fail closed.
- scheduler/tool.rs → tool.blood. Route the three project_hub timer actions through tool_at with Caller built from the authenticated thread, project and Construct directory.
- scheduler/hook.rs → post in hook.blood accepts the socket peer, method, path, normalized headers and body. Enforce the body limit in the listener before buffering. Only local peers can reach webhook in events.blood.
- The CLI routes the subject and the Construct schedules jobs. The shared HTTP listener still needs to forward hook requests. A webhook key lookup can still hold the writer during rotation. Do not switch off the Rust driver yet.
