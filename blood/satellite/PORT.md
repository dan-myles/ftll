# Satellite core

Use namespace ftll.satellite. T3 owns transfer.blood and the other machine
modules in separate files, with a separate PORT-machine.md. Supply
transfer_subject() returning ftll.store.Subject to open_store(dir, transfer_subject()).
Call on a blocking worker under ftll.store.Sqlite and std.sys.Random.
The caller holds the data directory lock and closes the returned database.
T3 implements the MachineServices layer from machine.blood in separate files.
The dispatcher sets MachineCall.peer from the link. prepare_machine authorizes
the call before the worker runs MachineServices.prepare. Return the typed reply
and events in MachineResult. Use the request ID for durable external work.
MachineServices.commit receives a borrowed database in the state owner's
transaction for short checks and writes only. The core appends the events and
receipt in that transaction. Never perform network or process work in commit.
Unsupported calls fail with RpcError. T3 may extend MachineResult with optional
typed data for transfer landing when needed.

| Rust satellite | Blood |
| --- | --- |
| src/manage.rs project edits | sidebar.blood handles project.pin, project.archive and project.identity with the project event and request receipt in one transaction. sidebar_tests.blood checks repeated edits, name validation, icon removal and archive dates. |
| src/orchestrator/composer.rs suggestions | suggest.blood checks the latest completed run, binds the selected login and filters one line of up to 160 characters under a 15 second deadline. scheduler.blood serializes login changes separately from message admission. |
| src/config.rs | config.blood parses satellite options, persists the machine name and locks the data directory. |
| src/layout.rs | layout.blood and layout_tests.blood checkpoint and move the legacy database under both locks. |
| src/approvals/files.rs | answer_files.blood and answer_files_tests.blood validate byte limits and save through pinned directories. |
| src/store/schema.rs | schema.blood, schema_tests.blood |
| src/store/mod.rs | store.blood handles transactions, receipts, bindings and slots. relocate.blood handles relocation. clone.blood records checkout completion and project registration together. |
| src/store/tests.rs | store_tests.blood exercises legacy search migration, receipts and restart. |
| src/store/messages.rs | store.blood reads backend message references. |
| src/store/prs.rs | prs.blood |
| src/store/composer.rs | composer.blood and outbox.blood handle projections, queue tickets, attachment storage and prompt reads. interrupt.blood stops replay before worker dispatch. recovery.blood marks stopped sends undelivered and ftll.opencode.pump withdraws uncertain inbox entries before sending. interrupt.blood permits the last completed turn to stop children with pending requests only while no root run is active. |
| src/approvals/policy.rs | policy.blood, policy_tests.blood |
| src/approvals/managed.rs | managed.blood and policy_tests.blood |
| src/approvals/project_config.rs | managed.blood checks ancestors and trust before dispatch. |
| src/projects.rs | projects.blood and dispatch.blood handle project.add and Construct-only project.attach. The writer checks both the canonical path and the shared project ID in the receipt transaction. |
| src/manage.rs scratch and delete | scratch.blood, dispatch.blood, orchestrator.blood, manage.blood and startup.blood. Construct-only creation commits the project and thread with one receipt. Deleting the bootstrap session keeps the folder. Running threads must be stopped first. Explicit deletion schedules confined answer-file cleanup on a worker. Relocation keeps the files. |
| src/threads.rs | threads.blood |
| src/queue.rs | threads.blood and queue.blood |
| src/orchestrator.rs | orchestrator.blood, events.blood, periods.blood and recovery.blood commit batches with checkpoints. scheduler.blood, service.blood and workers.blood run the command pool and gate each thread. The delivery gate stays held until the backend finishes a send. Missing independent run scheduling. |
| src/orchestrator/slots.rs | admission.blood reads the next durable ticket. drain.blood rechecks the oldest ticket or completed queue head before admitting a run. The no-agent role leaves queues untouched. |
| src/orchestrator/composer.rs | admission.blood commits new messages. queue.blood edits, moves, removes and discards. Send now rechecks queued text and attachments. catalog.blood and dispatch.blood list models, usage limits and slash commands and search project files on workers. retry.blood retries unshown deliveries and linked slot waits with their original item and message IDs. catalog.blood changes unpinned models. conversation.blood clears sessions and rewinds user messages within their session boundary. A queued retry after /clear receives a new identity and retains the previous delivery state. A crash between backend rewind and the local commit still needs reconciliation. commands.blood starts slash commands and compaction through the same slot queue. recovery.blood restores the run without repeating an uncertain command. busy.blood returns refused messages to the head and bounds the temporary run to 30 seconds. Known unsent queue entries receive a new backend ID. Uncertain ones retain their ID. For a shown interrupted reply, ftll.opencode.interrupted checks the original prompt in a stable idle session and retry.blood restores lost assistant items, clears the outbox and saves the receipt together. A live period, an idle marker or an ambiguous history still blocks this form of retry. See pin_gateway.blood for pinned logins. |
| src/approvals/mod.rs | approvals.blood handles policy admission, answer limits, update holds and status. answers.blood prepares, sends and commits decisions. workers.blood schedules responses. grants.blood rechecks pending cards against newly saved grants under the thread gate before sending a one-time answer. dispatch.blood attaches question files before dispatch. |
| src/orchestrator/import.rs | import.blood |
| src/server/mod.rs | handshake.blood accepts loopback clients. connection.blood decodes requests and restricts log subscriptions to the construct. |
| src/server/subscriptions.rs | subscriptions.blood reads snapshots, resumes cursors and pages the log. service.blood refreshes subscriptions after commits. snapshots.blood assigns each peer to one of four native readers with independent query-only connections and coalesces refresh requests. |
| src/uplink.rs | uplink.blood prepares registration and load notices, checks the construct role and verifies the reply. relay.blood drives readiness, heartbeat and reconnect for loopback TCP, pinned TLS, stdio and paired QUIC through IrohTarget.run_paths. The worker probes the backend on connect and heartbeat without delaying load updates. Missing live QUIC verification and device lanes. |
| tests/it/approvals.rs, tests/it/simulation/scenarios.rs | grant_tests.blood checks waiting and future requests, revocation, and a durable candidate guard after reopening SQLite. policy_tests.blood and manage_tests.blood cover config trust and machine caps. A loopback fixture also verified three waiting approvals, a later steer and revocation. |
| tests/it/git.rs, tests/it/files.rs, tests/it/repo.rs | files_tests.blood, git_tests.blood, git_reads_tests.blood, git_actions_tests.blood and script_tests.blood cover changed checkouts, stale writes, Git replay and setup trust. Full push-hook and multiple worktree scenarios still need comparison. |
| tests/it/sidebar.rs, tests/it/composer.rs | sidebar_tests.blood and manage_tests.blood cover project changes and login revision checks. admission_tests.blood covers concurrent admission and recovery. Scratch retention and the full pin and move race still need comparison. |
| tests/it/uplink.rs | uplink_tests.blood exercises role refusal, registration and scoped log delivery over a socket pair. An isolated Rust construct saw the satellite drop offline after a TCP proxy cut the connection. The same Blood PID rejoined and the original receipt replayed. |
| tests/it/handshake.rs | handshake_tests.blood uses connected sockets for role and legacy refusals. server_tests.blood exercises the host over ephemeral loopback TCP and verifies shell delivery. |

A Rust satellite on an ephemeral loopback port created a project and imported
a user message and reply. Subscription.start read the resulting database.
Both complete notifications matched the Rust JSON at sequence 7, including
the import notice and session boundary.

Additional mappings and remaining gaps follow.

| Rust satellite | Blood and remaining gaps |
| --- | --- |
| src/lib.rs, src/server/mod.rs | startup.blood supplies standalone(args) for the supervised and --no-opencode roles. SatelliteServices handles accounts and loadouts. The scheduler calls machine_immediate for management and trust changes. Credential requests skip receipts, including failure paths. Loopback and construct connections share a writer with separate reply queues. Missing remaining machine commands. server.blood runs ftll.link.Host on a native thread. reader.blood services reads and dispatch.blood prepares commands. |
| src/orchestrator/activity.rs, src/orchestrator/idle.rs | activity.blood keeps public labels for open items and coalesces shell updates to one per second. upkeep.blood schedules settlement scripts. idle.blood schedules cached user turns only during the current process. admission.blood verifies the latest run, input, shelf and slots before starting a summary. idle_tests.blood checks the timer and running divider. |
| src/orchestrator/resume.rs | resume.blood schedules the stored reset time, derives one request ID per stopped turn and clears it after the receipt. admission.blood rechecks status and finished count. |
| src/backends.rs | backends.blood supplies --no-opencode. recovery.blood applies the managed default cap and expires unattended runs and requests when the agent is explicitly disabled. Two disabled restarts after SIGKILL kept the outbox and queue at the same sequence. supervision.blood restores sessions and starts both supervisors and shell monitors when passed an initial ftll.opencode.State. startup.blood creates the initial state. recovery.blood and ftll.opencode.pump retry an unacknowledged first prompt only at an unchanged idle checkpoint after trust and permission checks. The outbox retains inline bytes and skill IDs. Startup observes history but withdraws unauthorized inbox entries, including raw paths and pinned logins before credential sync. Missing automatic redelivery of pinned messages and missing steers. |
| src/deferred.rs | deferred.blood and supervision.blood keep the link available on initial launch failure. Setup can install the pinned CLI through npm and start both servers with restored sessions and synchronized accounts. |
| src/hub.rs | commands.blood verifies the session permission profile on ordinary sends and slash commands. hub.blood requests hub context with a two second deadline. An unavailable Construct leaves the verified profile in place. Applying an unconfirmed change blocks delivery. |
| src/handoff.rs | handoff.blood writes and consumes private tool and executor endpoint records. supervision.blood arms both watchdogs, rebinds the private endpoints and renews the authenticated hold on adoption. |
| src/mcp.rs, tests/it/mcp.rs | mcp.blood and mcp_tests.blood resolve root and child callers from session metadata and check candidate guards and managed permissions. mcp_host.blood forwards authenticated calls with stable request IDs, adds issue checkout details and bounds reconnect retries. artifacts.blood uploads project files using the verified caller’s workspace. scenes.blood handles Baku. mcp.blood matches raw session metadata against normal and restricted bindings and rejects ambiguous roots. A loopback proxy dropped the Rust construct’s publication result. After reconnect, the MCP retry reused the same request ID and the construct returned the document through project_artifact read. |
| src/trace.rs | trace.blood returns local counts and percentiles for fixed operation names. trace_tests.blood checks privacy and timing. ftll.store.inspect_before opens SQLite read-only and interrupts scans after three seconds. Lock waits are limited to 250 ms. |
| src/diagnose.rs, src/doctor.rs | diagnose.blood accepts a configured CLI doctor and checks bounded JSON output. doctor.blood reports server, model, installation and data-directory health. deferred.blood handles setup.fix and construct-only update.opencode. CLI diagnosis requires a configured command. |
| files, attachments, artifacts | files.blood resolves scopes, refuses moved worktrees, serializes writes by workspace and routes list, read, write, find, editors, open and exist to workers. file_indexes.blood retains editor leases through launch, releases thread leases on deletion and caps the table at 256. Composer, file finder and grep share eight watched indexes by canonical path and directory identity. Searches retain their snapshots across workspace changes. The next lookup polls events and verifies timestamps every two seconds. grep.blood streams bounded search batches on workers and drops the cursor on disconnect or unsubscribe. Project editor leases expire on eviction or shutdown. Live MCP verification refused unbound sessions, traversal and a symlink leaving the workspace. A project Markdown file reached the Rust construct over a blob lane. |
| git/mod.rs, git/workspace.rs, git/ops.rs | git_reads.blood handles scoped refs, history, branch and working tree diffs, commit diffs, push previews and worktree lists via ftll.worktree. git_turns.blood compares scoped checkpoints and grouped workspaces. git_actions.blood and git_folder.blood dispatch Git mutations, git_restore.blood journals restores and undo. git_watch.blood streams status for subscribed threads. git_forge.blood handles forge and PR operations and git_draft.blood uses the thread session for commit and PR drafts. Background PR notifications are separate from live Git status. |
| repos.rs | repository.blood resolves registered copies or managed destinations. Heads, Receive and Send use ftll.worktree and the satellite blob store. Transfer locking is separate from the caller’s Git write lock. |
| git/autopilot.rs, git/autopilot/turn.rs, git/autopilot/checks.rs | autopilot.blood, pilot_turn.blood, pilot_checkout.blood and pilot_tests.blood. See the Autopilot port notes for recovery, fixture and remaining limitations. |
| git/checkpoint.rs, git/group.rs | git_checkpoints.blood queues captures per thread on creation, first run and completion, pins each repository tree and stores the checkpoint. git_tests.blood checks turn boundaries and ownership. workspace.blood creates grouped and single worktrees, checks setup trust and resolves existing checkouts. git_restore.blood handles grouped restore. checkout_settings.blood supplies branch prefixes and auto-pull. pull_checkout.blood fetches PR objects and checks the reviewed head before worktree creation. |
| src/terminal/mod.rs, src/terminal/pty.rs | terminals.blood reserves one ftll.terminals slot per thread and terminal. terminal_worker.blood canonicalizes the directory and runs one PTY and input writer per slot. service.blood closes deleted threads. |
| src/terminal/serve.rs, src/terminal/history.rs | terminal_view.blood pumps credit-limited input and output through lane_bridge.blood with ftll.terminals history offsets, resets and mode replay. terminal_tests.blood verifies a real PTY through a socket. The Rust construct attached, sent input, half-closed and received the shell output and exit. Listing and closing succeeded. local_lanes.blood applies the same transitions per loopback socket. A direct CLI check shared a shell across two attaches, refused invalid resize, and verified input, output and close. |
| src/scripts/mod.rs, src/scripts/ports.rs | scripts.blood and upkeep.blood use ftll.scripts for confined config reads, terminal commands and listening port discovery. User launches reserve a durable request before spawning. Automatic launches recheck the project, trust and checkout after reading config. A machine-wide queue waits up to ten minutes per settle script. script_tests.blood covers revocation. |
| src/clone/mod.rs, src/create.rs | create.blood reserves the project leaf, initializes Git and a README on a worker and records registration with its receipt. create_tests.blood checks collisions. The isolated CLI created one commit across retries, rejected relative paths and symlinks and used ~/Developer by default. clone.blood reserves destinations, streams progress, cancels and recovers interrupted jobs. A hard kill can leave a private staging folder. Recovery does not signal a process using only its saved PID. |

A temporary main called standalone with --no-opencode. On ephemeral TCP,
the Rust construct accepted registration, announced the satellite in its
fleet and forwarded project.add. Retrying returned the identical project. After a SIGKILL following the receipt, the construct observed offline then online, and replay returned the same project.
A Blood CLI satellite served both loopback and construct clients with the same project ID. With OpenCode enabled, a loopback client started a big-pickle turn, streamed READY and observed run.finished. With the Rust construct, big-pickle streamed READY, requested an edit, received
a once-only approval and changed the sample from FERN to OAK. A SIGKILL
during a third reply disconnected the satellite. After restart both OpenCode
PIDs were unchanged, all three runs completed, the three user messages
appeared once each and the last answer had 200 distinct lines ending in
“two hundred”.

needs ftll.link: Host needs the legacy JSON upgrade refusal supported by accept_client.
