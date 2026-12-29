# Construct agent tools

Register subject() and pass command and hub.tool_call uplink work to handle(db, dir, work, now).
Give uplink(db, dir, machine, call, now) the authenticated satellite machine.
Provide Router.command with the construct's command dispatcher, which must
join concurrent retries and honor the supplied derived request id. Each
worker uses a separate registry connection. Never derive machine, device,
session or scopes from arguments.

| ftll-commander/src | Blood | Remaining work |
| --- | --- | --- |
| tools/mod.rs, access.rs, agent.rs | subject, dispatch, access, commands, rows | Four SQL steps, typed targets, device and thread authorization, scoped replay of command results, nested redaction. Concurrent claims, mirror wait and chief exceptions remain. |
| tools/outside.rs | dispatch | Paired tool.call. HTTP bearer listener and stdio host remain. |
| tools/ask.rs | ask | Durable questions, oldest-first reads, idempotent answers and events. Returns pending immediately. Wake and Inbox projection remain. |
| tools/ask/private.rs | | Missing. Secret answers fail closed. |
| tools/machines.rs | machines | Role and load listing, status. Capability labels and route overlay remain. |
| tools/fleet.rs | rows, dispatch | 181 direct command mappings from ftll-mcp/src/tools/commands.rs, queue snapshot, captain Drive. Needs host router and subject handlers. Stream actions and remaining typed reads missing. |
| tools/thread.rs, talk.rs, output.rs | thread, send, talk, output | Launch, delegate, list, search, read, wait, send, steer, interrupt, organize, settle and mailbox. Transfer, offline reconciliation, chief budgets and wake-driven waits remain. |
| chief/idea | idea | Intake, ranking, delivery and audit. User choice and undo need chief integration. |
| tools/terminal.rs, devices.rs | | Missing. |
| canvas/mod.rs, canvas/tool.rs, visual.rs | | Missing. |

## Human actions

The catalog excludes credential values, signing in and pairing because a tool
must never read a key or grant itself access. Approval, trust, permission and
policy changes belong to people. The tool surface for paired clients follows
the granted scopes. A thread cannot answer Inbox questions, alter its login
or runtime mode, or move a transcript to another project. Use captain_drive
for named swarm files. Machine status filters other projects' threads.
Other unimplemented actions are gaps, not product decisions.
