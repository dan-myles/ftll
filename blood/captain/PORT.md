# Captains

- mod.rs and repositories.rs map to subject.blood, commands.blood, snapshot.blood and context.blood. Deletion records outstanding threads. The tick queues satellite deletion. pulls.blood exposes linked_pulls for the pull request host.
- drive/mod.rs and drive/tool.rs map to drive.blood and tool.blood. SQLite is authoritative. disk.blood projects the current files. Call reconcile at startup. The subject listens for writes and deletions. Hosts without event delivery can call reconcile on a single disk worker with the returned DriveCursor. Restores other files if one copy is blocked and reports the failure. Leaves unrecognized files and empty directories alone.
- inbox.rs maps to inbox.blood and feed.blood. Each mirror cursor advances with its effects. Call question(db, asked) inside the tool question transaction.
- wake.rs maps to wake.blood, batch.blood and satellite.blood. The worker claims under BEGIN IMMEDIATE and hands commands to the construct outbox. New sessions use construct.destination. Unreachable sends keep their request through backoff. Queued receipts are matched against mirrored queue removal and prompt.
- context.rs maps to context.blood. The chief subject handles hub.context and merges the role block with the project hub. The satellite enforces the profile.

Register all three subjects (captain, chief, swarm) before recovery. Call handle(work) on the default data directory or run(db, dir, work, now) on an isolated worker connection. The construct listener schedules each job. The captain job reads mirrors from durable cursors. Include snapshot in the hub response. The tool takes a verified thread and project, request id, arguments JSON and time in milliseconds.

Checked on a local satellite with a scripted OpenCode server. After a hard stop both the Construct and captain read their original Drive notes through MCP. Aging the captain session by 26 hours and making a pending batch event due produced one wake in a fresh thread. That thread read the same note. Further restarts left one completed wake. With five recent wakes seeded for one source, the next event remained pending and triggered a five-minute pause.
