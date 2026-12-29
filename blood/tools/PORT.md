# Construct agent tools

Register subject(), private_subject(), visual_subject(), canvas_subject(), and the captain, chief, swarm and scheduler subjects. Pass canvas commands and item events to serve_canvas(dir, subjects, work, live)
and tool work to serve_work(dir, subjects, work, live, state), or provide your own Router and pass command and hub.tool_call uplink work to handle(db, dir, work, now).
Register ftll.loadouts.subject() and ftll.vaults.subject() for private answers. Route private_answers work directly to private_answer_with_env(db, dir, move work, now) on the vault owner. Never queue or log this input.
Create state once with runtime() and release it after workers stop with close(move state). Provide std.sys.Env.Fixed with a snapshot on workers. Register ftll.feedback.subject() for issue.
Give uplink(db, dir, machine, call, now) the authenticated satellite machine.
Provide Router.command with the construct's command dispatcher, which must
join concurrent retries and honor the supplied derived request id. Each
worker uses a separate registry connection. Never derive machine, device,
session or scopes from arguments.

| ftll-commander/src | Blood | Remaining work |
| --- | --- | --- |
| tools/mod.rs, access.rs, agent.rs | subject, dispatch, access, commands, rows | Four SQL steps, typed targets, device and thread authorization, scoped replay of command results, nested redaction and sorted JSON object keys for command replies. Chief decision requests, pauses and targeted audit are wired. push.blood binds a hook approval to the caller, preview and hook digest. It rechecks the caller and target after the wait. runtime joins concurrent calls by authenticated principal, tool and request. Delegate waits up to five seconds for the first child mirror. |
| tools/outside.rs | dispatch | Paired tool.call. serve_http admits a bearer with the construct authentication layer. The host must restrict peers to the local machine or LAN, terminate TLS and bound the body before buffering. The CLI owns listener registration and the outside transport. |
| tools/ask.rs | ask | Durable questions, oldest-first reads, idempotent answers and events. Crew and app Inbox projection through entries and queue_answer. Routed waits up to 600 seconds, polling the registry at 250 ms intervals. |
| tools/ask/private.rs | private | Metadata-only request_secret and admin-only create, revision, receipt and acknowledgement. Administrator 1Password references use a bounded op read outside the transaction. Recheck the device and question under the write lock. The standalone private_answer without Env and Process refuses references. The vault and registry use separate databases. A crash after vault creation can leave an unregistered name that needs owner recovery. |
| secrets/tool.rs, feedback/tool.rs | dispatch, live | Routed passes the authenticated machine and scoped request to vaults.tool, and rechecks the reporting machine before providing LinkedReporter with the linked checkout and backend health. LocalVault handles private issue data. build.blood provides authenticated Build Agent, per-spec approval and waits through builds.Routed. |
| tools/machines.rs | machines | Role and load listing, status. Reported labels, roles and unavailable capabilities come from current link generations. Status gets the live route from the authenticated generation. |
| tools/fleet.rs | rows, dispatch | 181 direct command mappings from ftll-mcp/src/tools/commands.rs, queue snapshot, captain Drive. live.blood routes through destination and Live.request, with a separate registry connection per call. Autopilot control always marks the requester as an agent. Local dream, hub, artifact, board, memory and queue commands use construct.local_command. Registered handlers receive the live link for repository and account work. Live.network serves checked clients and authenticated HTTP requests. Live.remirror requires an administrator client link because the broker rechecks the live session before dropping a mirror. The HTTP worker has no client slot. streams implements Git status, linked PRs, bounded grep and account names. Outside callers can read automation and swarm snapshots. The outside queue provides the scheduler calendar to combined_queue for quiet hours and includes pending questions, Chief decisions, account alerts, cleanup and Autopilot reviews. Outside swarm batches use outside_tool_at with read or operate checked before dispatch. |
| tools/thread.rs, talk.rs, output.rs | thread, send, talk, output | Launch, delegate, list, search, read, wait, send, steer, interrupt, organize, settle and mailbox. Chief launches bind token reservations to their children. Offline messages use the construct outbox for 24 hours and waits follow delivery. Transfer asks repos for each missing checkout on the online destination, rechecks authority after each job and waits up to five minutes for the construct driver. Checkout discovery and transfer use the same request ID to skip jobs on replay. Wake-driven waits remain. |
| chief/idea | idea | Intake, ranking, delivery and audit. chief.queue routes user choices and chief.commands handles undo. |
| tools/terminal.rs, devices.rs | terminal | List, close, open, run and read via authenticated satellite lanes with bounded output. devices implements hosts, lease, status, run, release and recovery through the device_leases job. Real Simlock hardware is unverified. |
| canvas/mod.rs, canvas/tool.rs | canvas | Chief-only describe, apply and clear, checkpoint recovery, client describe and clear. feed.blood folds current chief assistant lines once. Act checks the displayed revision, records the trail and queues the visible chip text. canvas_since returns snapshots and replay patches. SubscribeCanvas uses the host callback for replay and updates. |
| visual.rs | visual | Register set_renderer(state,pool) with live ftll.visual workers. serve_visual(dir,work,state) stores checked HTML and charts as blobs. set_base and page serve up to 64 browser links for ten minutes. Route artifact.preview, artifact.open and artifact.share to serve_visual and /artifact/ and /shared/ to artifact_http with the same runtime. Concurrent renders join once. The cache holds 512 successful results. Every six hours visual_cleanup removes up to 1024 week-old renders, retaining blobs used by skills or artifacts. |
| hub/board/tool.rs | board | Project-scoped task and post reads, channel listing and atomic posts, mentions, limits and Inbox events. tasks and lease implement edits, claims, dependencies, completion, review limits and unblocking. Task moves call the scheduler. New tasks inherit the named swarm label. |
| hub/outbox.rs | hub | notify_user for project leads, timers in timers.blood and two-hop project messaging in federation.blood. groom.blood suggests changes to the caller’s Board. trigger_dream uses the project’s enabled swarm and Chief budget. bootstrap_project uses the construct seed and claim handler. Chief notices and durable answers use the same construct handler. |
| hub/memory/tool.rs | dispatch | project_memory_checked handles project memory, dream inputs and finish after verifying the calling thread. |
| hub/artifact/tool.rs | dispatch, visual | project_artifact delegates to construct with the visual HTML sanitizer. Satellite artifacts.blood handles uploads from the authenticated workspace. |

## Human actions

The catalog excludes credential values, signing in and pairing because a tool
must never read a key or grant itself access. Approval, trust, permission and
policy changes belong to people. The tool surface for paired clients follows
the granted scopes. A thread cannot answer Inbox questions, alter its login
or runtime mode, or move a transcript to another project. Use captain_drive
for named swarm files. Machine status filters other projects' threads.
People review Git hooks, builds, vault access, board grants, cleanup, Chief
decisions and Autopilot proposals. An agent answering any of these could
authorize its own work. The same rule protects standing orders, persistent
habits and changes to a swarm's repositories because they change what later
runs can do. Opening files in another app stays with the person at that
machine. Ordinary Inbox replies remain available to paired operators.

## Verification

On isolated, empty constructs, Rust and Blood matched on the CLI catalog,
MCP initialization and listing, a rejected credential and ten reads through
both the CLI and HTTP. These covered machine, project, swarm, automation,
thread and loadout lists, queue list and questions, settings and Inbox.
A separate Asia/Tokyo quiet-hours check reported the same hold and expiry
through the CLI and HTTP in both implementations.
On local satellites with OpenCode disabled, the machine list also matched
over both transports after normalizing generated machine IDs. The CLI matched
Rust when adding a catalog server, assigning and unassigning it globally,
reading back both changes and refusing a remirror of an unknown machine.
Live providers, hardware, real 1Password and the full mutation catalog
have not been compared end to end. Treat remaining gaps as missing features.

The expanded check compared 62 CLI and HTTP results on temporary TCP
constructs. After normalizing temporary paths and ports, 60 matched. On both
transports, update status reported that this construct could not verify
service ownership. Tools forward the live construct answers. Local machine
status with a satellite connected had the same keys and local route, with
different log IDs, timestamps and software identifiers.

### Live MCP and mutation checks

Two TCP satellites on one Mac used disposable homes and a shared project.
With OpenCode and gateway Haiku, the parent transcript recorded launch and
wait, the child ran on the second satellite, and both returned TULIP.
The same live parent returned DAFFODIL after a queue text answer and
DISMISSED after a second question was dismissed.

For deterministic timing an OpenCode fixture called the satellite's HTTP
MCP server with its session ID. A steer wrote one attributed message on the
existing run. Interrupt and wait returned that run's ID and interrupted
status. The satellite replies Accepted for a steer. Rust's thread tool
reported an error after this successful write, so Blood accepts this reply
for steers to prevent a retry from sending the message twice. A separate
offline send appeared once in the child's transcript after restarting the
construct and reconnecting the satellite. The fixture also exercised both
artifact byte limits and compared the published blobs with their sources.

The 181 direct mappings in rows.blood were exercised with Rust command
fixtures from blood/protocol. The thread sent 159 through MCP. A local
operator sent the 22 outside-only memory and artifact actions via tool.call.
A second operator pass covered 167 mappings. Many inputs deliberately had
no matching thread, project or machine. Those runs checked decoding,
authorization and refusal. They cannot prove a successful write. Network
and Executor status now work from a thread while remirror and installation
still require an administrator.

Separate runs on real temporary targets checked the following effects.

- The satellite stored the new thread title, pinned and settled shelves,
  edited queue order, empty queue after removal and send-now, thread
  deletion and project archive. The registry stored the machine label.
- A file write changed the checkout, a branch became current and the commit
  appeared in Git history. The terminal created a file in that checkout.
- Captain events recorded crew join and release, reset, archive, restore
  and deletion. Drive read returned the revision just written. Queue pause
  appeared in the next queue snapshot.
- The automation list reflected update, pause, resume, run and deletion.
  Loadout resolution reflected assignment and removal. A backup appeared
  in the backup list. A memory revert restored the original text. Artifact
  read returned the pin, tags, archive state and resolved comment.

The remaining positive checks include external forge operations, machine
setup, Executor installation, credential-dependent actions and recovery
from specific delivery failures. No publication, account change or machine
installation was attempted against a user's environment.
