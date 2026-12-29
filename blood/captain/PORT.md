# Captains

- mod.rs and repositories.rs map to subject.blood, commands.blood, snapshot.blood and context.blood. Deletion records outstanding threads. Satellite deletion and linked pull filtering remain.
- drive/mod.rs and drive/tool.rs map to drive.blood and tool.blood. SQLite is authoritative. The disk copy and startup sweep in drive/disk.rs remain.
- inbox.rs maps to inbox.blood and feed.blood. Each mirror cursor advances with its effects. Cleanup worker accounting and question routing remain.
- wake.rs maps to wake.blood, batch.blood and satellite.blood. The worker claims under BEGIN IMMEDIATE and hands commands to the construct outbox. Automatic model/layout resolution for new sessions, queued run recovery and live satellite verification remain.
- context.rs maps to context.blood. The host needs to request context for every turn and enforce the planner profile.

Register all three subjects (captain, chief, swarm) before recovery. Call handle(work) on the default data directory or run(db, dir, work, now) on an isolated worker connection. Schedule each job repeatedly. The captain job reads mirrors from durable cursors. Include snapshot in the hub response. The tool takes a verified thread and project, request id, arguments JSON and time in milliseconds.
