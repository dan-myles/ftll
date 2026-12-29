# Construct port inventory

Paths are relative to `native/crates/ftll-commander/src`. This is a work in progress. A row with a target describes only the behavior present there. Missing work blocks cutover.

L1 owns network, relay, reach, wake, push and remaining listener work.

| Reference | Blood files | Coverage |
| --- | --- | --- |
| `auth.rs` | [auth.blood](auth.blood), [devices.blood](devices.blood), [listen.blood](listen.blood), [server.blood](server.blood) | TCP credentials, pairing and active-device checks. Active links check revocation on each turn. QUIC binds the caller to its authenticated endpoint. Device lists and revocations use live authenticated link counts. |
| `auth/devices.rs` | [auth.blood](auth.blood), [devices.blood](devices.blood) | SQLite pairing codes, approvals, token hashes and key revocation. |
| `auth/scopes.rs` | [scopes.blood](scopes.blood) | Command and request scope checks, including the requested action and held scopes in refusals. |
| `auth/tests.rs` | [auth_tests.blood](auth_tests.blood), [scopes_tests.blood](scopes_tests.blood) | Coverage includes pairing replay, approvals, revocation, scope and registration checks. A live read-only client listed machines, was refused a backup, then lost access on revocation. |
| `backup.rs` | [backup.blood](backup.blood), [config.blood](config.blood) | Local snapshots, retention, restores and startup checks. Status, manual backup, archive commands and [nightly scheduling](nightly.blood) on the backup worker. |
| `backup/archive.rs` | [archive.blood](archive.blood), [backup_tests.blood](backup_tests.blood) | Streamed export and verified restore. |
| `backup/bundle.rs` | [archive.blood](archive.blood) | [Export](bundle.blood), [import](bundle_import.blood) and [OpenSSL sealing](bundle_crypto.blood). Tested both ways with the Rust CLI, including file keychain, vault and TLS identity. OS keychain migration remains unverified. |
| `backup/snapshot.rs` | [backup.blood](backup.blood), [backup_tests.blood](backup_tests.blood) | SQLite copies, restartable restore, entry checksums and log verification. |
| `blobs.rs` | [blobs.blood](blobs.blood) | Shared ftll.blobs store rooted in the construct folder. [Exclusive startup](config.blood) removes interrupted uploads before serving clients. [Worker transfers](carry.blood) check size and SHA-256 and wait for acknowledgement. |
| `config.rs` | [config.blood](config.blood) | TCP flags, paths, relay choices and HTTP(S) URL parsing through ftll.link. |
| `core.rs` | [core.blood](core.blood), [mirror.blood](mirror.blood), [registry.blood](registry.blood), [subjects.blood](subjects.blood) | Database open, event writes and mirror recovery. Live fanout through [broker.blood](broker.blood). [Registration](../cli/subjects.blood) supplies SQL checks for empty queues before dispatching [background jobs](subjects.blood). |
| `devices.rs` | [schema.blood](schema.blood) | Lease schema, [placement, fleet release, setup checks and lease recovery](../tools/devices.blood), [background renewal and release](../tools/runtime.blood) and [fleet snapshot](fleet.blood). |
| `fleet.rs` | [fleet.blood](fleet.blood) | Live load, peak history, health, settings, labels and tool capabilities. Config.home identifies a colocated satellite. |
| `flows.rs` | [flows.blood](flows.blood), [workers.blood](workers.blood) | Live per-link counters, per-viewer 250 ms rates, app visibility and idle suppression. Link metrics supply the current route and measured round trip for TCP and QUIC sessions. |
| `hub/artifact.rs` | [schema.blood](schema.blood), [hub_read.blood](hub_read.blood) | [Read](artifact_read.blood), [publish](artifact_publish.blood), [edit and comment](artifact_write.blood), [queue answers](artifact_queue.blood). The tools dispatcher supplies CheckedHtml. The CLI registers the visual renderer when fonts are available. |
| `hub/artifact/kv.rs` | [hub_read.blood](hub_read.blood) | Project revision and [per-artifact reads, limits and atomic changes](artifact_kv.blood). |
| `hub/artifact/page.rs` | [http.blood](http.blood) | Bounded HTTP handoff, sandboxed responses, [signed version links and preview](artifact_links.blood). Links follow the advertised listener address. The CLI uses the tools renderer. Isolated CLI checks covered sandboxed HTML, altered paths, revocation and stale generations. |
| `hub/artifact/share.rs` | [artifact_shares.blood](artifact_shares.blood) | In-memory snapshots, credential checks, reviewed comment ranges, generation-checked revoke and expiry. |
| `hub/artifact/tool.rs` | [artifact_tool.blood](artifact_tool.blood), [server.blood](server.blood) | Agent actions and client commands. Tool dispatch in ftll.tools. The tools visual subject handles preview, open and sharing. |
| `hub/board/mod.rs` | [board_write.blood](board_write.blood), [board_tasks.blood](board_tasks.blood), [board_driver.blood](board_driver.blood) | Client commands, receipts, expiry, notices and inbox. [Board automation claims](board_fires.blood) commit with task creation, moves, unblocking and lease expiry. Feedback integration needs verification. |
| `hub/board/queue.rs` | [board_queue.blood](board_queue.blood), [board_write.blood](board_write.blood) | Review grants and post decisions, atomic queue answers, receipt recovery, inbox and pending notices. Notice delivery uses the hub driver and the outbox. |
| `hub/board/tool.rs` | [board.blood](../tools/board.blood) | Agent commands in ftll.tools. |
| `hub/board/view.rs` | [board_view.blood](board_view.blood), [subscriptions.blood](subscriptions.blood) | Task and post subscriptions, counts, label facets, paging, detail and dependencies. Query optimization remains. |
| `hub/bootstrap.rs` | `bootstrap.blood` | Transactional project setup, seed receipts, cross-project admission and replay. The tools package dispatches bootstrap_project. |
| `hub/breaker.rs` | [hub.blood](hub.blood), [hub_tests.blood](hub_tests.blood) | Churn and failure alerts. |
| `hub/context.rs` | [hub_context.blood](hub_context.blood) | Authenticated project context, role, fleet hints, board, memory, artifacts and worker summaries. The Chief handler merges captain context. |
| `hub/dream.rs` | [schema.blood](schema.blood), [dream_read.blood](dream_read.blood) | History, coverage, [claims](dream_claim.blood), [local and UTC scheduling](dream_schedule.blood), [driver](dream_driver.blood), [commands and guarded reverts](dream_commands.blood). CLI up provides DreamCalendar and DreamChief. hub_wake calls drive_dreams. Isolated protocol probe exercised worker creation, brief, duplicate start and stop against a simulated satellite. |
| `hub/dream/drift.rs` | [dream_drift.blood](dream_drift.blood) | First-page repository citations and symbols, capped findings, partial-check warnings. Host routes files.exist after the claim commits. |
| `hub/dream/queue.rs` | [dream_queue.blood](dream_queue.blood) | Proposal decisions preserve later habit edits and claimed tasks. |
| `hub/dream/tool.rs` | [dream_inputs.blood](dream_inputs.blood), [dream_finish.blood](dream_finish.blood), [memory_tool.blood](memory_tool.blood) | Linked-worker paging, proposals, completion and trigger_dream. The tools router supplies the project worker and repository checks. |
| `hub/federation.rs` | [federation.blood](../tools/federation.blood) | Tools package owns project messages and listing. |
| `hub/grooming.rs` | [groom.blood](../tools/groom.blood) | Tools package owns Board suggestions. |
| `hub/inbox.rs` | [notices.blood](notices.blood) | Notice replies and [mirrored completions](hub_feed.blood) for workers and PMs, including replay and breaker trips. |
| `hub/memory.rs` | [schema.blood](schema.blood), [hub_read.blood](hub_read.blood) | [Memory reads](memory.blood) and [client changes](memory_write.blood) with revisions, habit promotion and open-request guards. [Agent edits](memory_tool.blood) preserve thread attribution and track active dream writes. |
| `hub/memory/diff.rs` | [memory_diff.blood](memory_diff.blood) | Bounded unified diffs. |
| `hub/memory/disk.rs` | [memory_disk.blood](memory_disk.blood) | Synced file replacement, symlink checks and startup reconciliation. |
| `hub/memory/tool.rs` | [server.blood](server.blood) | Client commands and [agent actions](memory_tool.blood). Dream inputs and finish resolve the active run and check citations. |
| `hub/mod.rs` | [hub.blood](hub.blood), [schema.blood](schema.blood) | Pause and reorder. [Hub subscriptions](hub_read.blood) include sessions, activity, workers, inbox and wakes. [Hub commands](hub_write.blood) update state and events atomically. The [wake driver](hub_wake.blood) handles PM requests. The CLI adds [swarm and Chief contributions](../swarm/contributions.blood). |
| `hub/outbox.rs` | [notices.blood](notices.blood) | Lead notices, deduplication and atomic answers. Chief notice handling and durable replies. |
| `hub/rotation.rs` | [hub.blood](hub.blood), [hub_tests.blood](hub_tests.blood) | Rotation policy and brief. |
| `hub/usage.rs` | [hub.blood](hub.blood) | Metrics reads and [per-run role accounting](hub_feed.blood). |
| `hub/wake.rs` | [hub_wake.blood](hub_wake.blood), [hub_feed.blood](hub_feed.blood) | PM placement, rotation, wake claims, dispatch and retries. One-second scheduling, explicit deletion before replacing a missing PM. A live scripted satellite created the PM, received one message for a repeated manual wake and settled it through run.finished. Rotation under load remains unverified. |
| `lib.rs` | [config.blood](config.blood), [subjects.blood](subjects.blood) | Startup, lock and subject interface. Registered jobs run serially per name. Ordered [event delivery](subject_events.blood) with durable per-subject cursors and retries. |
| `listen.rs` | [listen.blood](listen.blood), [reach.blood](reach.blood), [config.blood](config.blood) | TCP, TLS, specific addresses and inherited loopback listener. |
| `mirror.rs` | [mirror.blood](mirror.blood), [mirror_tests.blood](mirror_tests.blood) | Path checks, cursor, feed fencing and recovery. [Remirror](remirror.blood) journals the reset and retains the old SQLite file before restart. |
| `network.rs` | [network.blood](network.blood), [quic_host.blood](../link/quic_host.blood) | Concurrent QUIC sessions, lane streams, peer admission, network status and mDNS. With TCP selected, only a non-auto relay setting starts QUIC. machine.network reports authenticated QUIC peers, route changes and listener retry status. QUIC reports LAN paths separately. TCP links remain outside machine.network. |
| `outbox.rs` | [outbox.blood](outbox.blood), [outbox_tests.blood](outbox_tests.blood), [satellite.blood](satellite.blood) | Transactions, ordering, expiry, replay and reconnect delivery. Periodic sweep while handling links. |
| `placement.rs` | [registry.blood](registry.blood), [settings.blood](settings.blood), [server.blood](server.blood) | [placement.blood](placement.blood) selects current checkouts by role, load and slots and pins models and layouts. [First-thread placement](first_checkout.blood) requests a missing checkout from the repository worker for a named host or, when no eligible online host has a copy, the least busy eligible host. The original request resumes after the checkout reaches the mirror. Verified named and automatic placement and replay with two Blood machines, a local Git remote and OpenCode. Event decoration. Forwarded requests honor the configured home. |
| `push.rs` | [push.blood](push.blood) | Generation checks, coalescing and retry helper. A standalone probe exercised link-up and change dispatch. Feature owners still drive their own pushes. |
| `queue.rs` | [queue.blood](queue.blood), [schema.blood](schema.blood) | [queue_view.blood](queue_view.blood) covers approvals, input and notices. [Alert answers](queue_alerts.blood) recheck the current breaker, offline, configuration or account key before recording a dismissal or resetting a breaker. [Presence and return briefs](queue_brief.blood), [host contributions](contributions.blood), Board and artifact answers. Quiet hours use [scheduler time zones](../scheduler/calendar.blood) with the system clock as fallback. |
| `queue/decision.rs` | [queue.blood](queue.blood), [queue_tests.blood](queue_tests.blood) | [queue_view.blood](queue_view.blood) preserves supplied cards and explains approval, input, breaker, grant, dream, push hook, private value, build, vault, Chief and author decisions. |
| `reach.rs` | [reach.blood](reach.blood) | Saved reach and live TCP, QUIC and relay rebind. A Rust client kept its session across both changes in direct and private relay modes. Switching relay providers may require reconnect. |
| `registry.rs` | [registry.blood](registry.blood), [mirror.blood](mirror.blood) | Persisted machine events and restart recovery. Live heartbeat overlay in [fleet.blood](fleet.blood). |
| `relay.rs` | [relay.blood](relay.blood), [relay_host.blood](../link/relay_host.blood) | Authenticated private relay, address discovery, n0 selection and publication. Tested 20 concurrent Rust peers and a 100 MiB upload and download via private relay. WAN failover remains unverified. |
| `release.rs` | [updates.blood](updates.blood), [update_driver.blood](update_driver.blood) | Signed intake, version and channel checks, staged install, idle window, durable restart intent. Host service admission and restart belong to the CLI. |
| `release/apps.rs` | [update_apps.blood](update_apps.blood) | Desktop offers pin the latest authenticated client generation. Scheduled by the updates subject. Isolated probe recovered a restarting Construct. A live signed app rollout remains untested. |
| `release/fleet.rs` | [update_fleet.blood](update_fleet.blood) | Journal, attempt history, retry, recovery and canary selection. Scheduled by the updates subject. Isolated probe recovered a restarting Construct. R1 verified Rust to Blood handoff and a late satellite with an aged journal on throwaway machines. |
| `schema.rs` | [schema.blood](schema.blood) | Construct migration sequence. |
| `search/mod.rs` | [reports.blood](reports.blood) | Round-robin FTS results. [Window searches](window_search.blood) read four mirrors concurrently and suppress superseded results per client channel. SQLite checks the shared 250 ms deadline every 2,000 instructions. An in-flight query on a superseded channel can run until the deadline. |
| `server/agents.rs` | [agents.blood](agents.blood) | One-shot Git and grep subscriptions with generation checks, deadlines, result limits and unsubscribe. Terminal attachment supports bidirectional IO. |
| `server/clients.rs` | [server.blood](server.blood), [devices.blood](devices.blood) | Client request loop. Shell, thread, fleet and [automation subscriptions](subscriptions.blood) with scheduler snapshots and the advertised webhook address. [file_lanes.blood](file_lanes.blood) handles blob uploads, downloads and admin backup downloads. Terminal and screen relays in [relay_lanes.blood](relay_lanes.blood). |
| `server/files.rs` | [streams.blood](streams.blood) | Search by thread or checkout, cancellation and lost batches. |
| `server/fleet.rs` | [subscriptions.blood](subscriptions.blood) | Fleet snapshots with admin visibility, software, activity, leases, busy counts and recent moves. The CLI supplies rentals and SSH jobs for admins. Loadout status refreshes on a worker while subscribed. The [fleet view](fleet.blood) counts held leases and reports device and scene capabilities. Physical device capacity has not been verified. |
| `server/mod.rs` | [listen.blood](listen.blood), [server.blood](server.blood), [config.blood](config.blood) | Concurrent TCP handshake and dispatch in [workers.blood](workers.blood) and [broker.blood](broker.blood). Readiness-driven [connection host](../link/host.blood) and concurrent extension handlers. [Worker connections](read_workers.blood) handle search, usage, project and machine lists, settings reads, context, dream history and memory reads. A separate worker serializes backups. Subscriptions still run on the owner. |
| `server/router.rs` | [server.blood](server.blood), [satellite.blood](satellite.blood) | [forward.blood](forward.blood) forwards core and file commands by thread, project and home. Includes online replies and offline delivery. [Multi-machine reorder](reorder.blood) and project moves with ownership checks. Project and thread replies wait up to five seconds for their mirrors. For placement.project_add the wait can extend to the remaining request budget so the next trust or create command sees the checkout. Repository actions route by thread or checkout. Live up with OpenCode disabled returned a local diagnosis and the GitHub repository reply with sign-in guidance. [Repository service](../repos/live.blood) aggregates clone jobs within a shared deadline, currently querying machines sequentially. |
| `server/satellites.rs` | [satellite.blood](satellite.blood), [mirror.blood](mirror.blood) | Registration, log subscription, outbox delivery and generation-bound [live worker calls](live.blood). [Authenticated uplinks](uplinks.blood), machine.ready, config.applied and authorized config.blob lanes. Generation-bound [MCP replies](tail.blood), [build log reads](reader.blood) and registration labels. Worker pairing and [SSH stdio](ssh_links.blood) with pinned registration. Build offers and remaining notices need verification. |
| `server/satellites/tests.rs` | [auth_tests.blood](auth_tests.blood), [mirror_tests.blood](mirror_tests.blood) | Machine binding and feed supersession. A live fleet subscription followed load and backend notices across two generations and ignored stale health. The same probe committed a matching config restart receipt and forwarded a Git update to the original thread subscription. |
| `server/screens.rs` | [relay_lanes.blood](relay_lanes.blood) | Screen and scene tickets, credit, input scopes and closure. |
| `server/subscriptions.rs` | [subscriptions.blood](subscriptions.blood) | Shell, thread and Chief canvas snapshots and replay. Live fanout, [event decoration](placement.blood) and [live Git relay](streams.blood). |
| `server/terminals.rs` | [relay_lanes.blood](relay_lanes.blood) | Terminal requests, attachment relay, read-only input filtering and half-close. |
| `settings/mod.rs` | [settings.blood](settings.blood) | Get, set and pairing duties. [MCP assignments](../loadouts/settings.blood) use loadout revisions. [Placement](placement.blood) pins models and grouped repositories and refuses disabled providers. [Loadout delivery](../loadouts/retry.blood) polls the settings revision every five seconds. The [CLI diagnostics layer](../cli/diagnostics.blood) applies committed global OTLP settings on startup and after requests, with a periodic check for external changes. Request spans cover listener dispatch, excluding worker execution. |
| `settings/store.rs` | [settings.blood](settings.blood), [settings_tests.blood](settings_tests.blood) | Values, revisions, receipts and expiry. |
| `settings/usage.rs` | [reports.blood](reports.blood) | Local calendar ranges, totals and price overrides. Deadline checked between queries. |
| `transfer.rs` | [schema.blood](schema.blood), [mirror.blood](mirror.blood), [queue.blood](queue.blood) | [Atomic pin and switch](transfer.blood), [restartable driver](transfer_driver.blood), verified blob lanes and durable release or rollback. [Git subscriptions](streams.blood) follow the committed holder. Missing checkouts use the [repository worker](../repos/live.blood) before the transaction rechecks each project. A disposable local Git remote and scripted satellites verified repos.heads, repos.receive, project.attach, the mirrored checkout, a 1.5 MB transfer and release. |
| `update.rs` | [update_commands.blood](update_commands.blood) | Status, check, now, fleet, logs, retry and signed satellite updates. Older paired apps with operate or admin can fetch the signed archive through `update.app` and the ordinary read-only blob lane. Other update commands require admin. The archive must contain the same executable digest as this Construct. The writer reuses the verified blob and limits download attempts to one per minute. No unsigned local build offers. OpenCode forwarded to the satellite. CLI dispatch is wired. The [CLI host](../cli/handover.blood) holds the home satellite writer through installation. A rollback blocks another automatic attempt at the same version. |
| `wake.rs` | [wake.blood](wake.blood) | Wake planning, deduplication and retry helper. A standalone probe verified duplicate suppression and retry delay. Feature schedulers still run independently. |


## Network recovery checks

The construct waits on the QUIC and address discovery sockets, relay listener,
subscriber sockets and broker waker. OpenSSL timers, peer deadlines, relay
membership checks and mDNS determine when to wake without traffic. A driver
failure retires the previous sessions and retries after 250 ms, doubling to
30 seconds. A 30-second run resets that delay.

Local checks used throwaway homes and explicit private relay mode. Holding the
configured relay port busy produced three increasing retry delays in
`machine.network`. Releasing it restored service. A separate build injected
a driver failure with direct and relay sessions live. Both resumed with the
same construct process and previously advertised ports. For a sleep and
network-change check, the construct and two clients were suspended for 22
seconds. A UDP proxy changed its source port and the reconnecting relay
client got a new forwarded TCP connection. Both resumed their saved cursors
and received fresh `machine.network` replies. This exercised local forwarding
and process suspension. Physical sleep and a WAN switch remain untested.

## Project and named swarm recovery

A local Blood `ftll up` with the decision card change from 21fa945ef ran with two disposable Git repositories,
the file keychain and OpenCode. A loopback proxy counted every request to
the Haiku gateway, including titles and tool continuations. This was one
machine, with no desktop window. The client used placement and trust requests
for setup and approved individual tool calls. It read the databases to check
results, without writing to them.

1. `ftll call swarm` enabled and configured the project lead. A `thread send`
   asked it to create two Board tasks, make the second depend on the first,
   ask which fruit to use and send a worker for each in turn.
   `queue list` showed the question. `queue answer` chose Plum. The lead
   received one answer and launched one worker with Plum.
2. After the first worker claimed and finished #1, we killed the service
   before the next wake. On restart the lead received completion, readiness
   of #2 and the worker report together in one wake. A second worker claimed
   and finished #2. The lead reported Plum and both tasks were Done. The
   three threads were idle. A separate loopback run killed the service
   during the first lease while OpenCode was still generating. The worker
   continued after restart and neither task retained a lease.
3. `swarm create_named` pinned a captain to the second repository's host.
   `drive_write` set a code in CREW.md. After `wake_named`, the captain
   launched a worker without putting the code in the brief. The worker
   returned the code. The captain reported it during the first turn and
   repeated the report on the completion wake, without dispatching again.
4. With the client closed, a one-minute interval started a template thread.
   It returned the requested inventory marker. The client reconnected and
   paused the interval. One fire was done with zero retries.
5. `memory dream` started a dedicated worker. It revised two files, including
   `facts/fruit-choice.md`, and the lead received one completion wake.
   After another 29 seconds the counts were unchanged at 12 completed runs,
   four settled project wakes, two settled captain wakes and 36 gateway
   requests. Nothing was running.

For comparison, a scripted model that ended its turn without calling
`dream_finish` left the dream running and a second start was refused.
The driver allows two quiet minutes before it marks an unfinished turn
partial, as in Rust. A question without a decision card used to return
only “Invalid client request”. A live tool retry on loopback received the
required fields, supplied the card and reached the Inbox.

Two separate Haiku checks covered the other automation actions.

- We stopped the service across a one-minute deadline. On startup one
  missed fire woke the named captain. We paused the timer, approved the
  launch and got the crew code back. A second restart left one fire, one
  worker, two settled wakes and three completed turns. Nine gateway
  requests included titles and tool calls.
- A webhook for a named swarm read three items at `/fruit`. Missing items
  returned HTTP 422. Valid input returned 202 and a repeat returned 200.
  We killed the service with all three items queued. The same delivery
  returned 200 after restart.
  One batch ran with two workers at a time, one attempt per item and a
  single completion wake for the captain. All three requests included
  their item key and the CREW.md code. The workers returned the code but
  took “key” to mean a key in the instructions and added an explanation.
  The batch counted successful turns, without checking the reply format.
  This used eight gateway requests.

Rust schedules the same captain completion wake even when the captain
already read the worker’s answer. In the reference, `captain/inbox.rs`
records each ordinary crew finish. After the current wake settles,
`captain/wake.rs` claims those pending events. The second report depends
on what the model says on that turn.

### Mixed load on a small machine

At `e778e7b49`, including `7d4691014`, a disposable loopback `ftll up`
ran with `ulimit -Su 1024` and `BLOOD_THREADS=4`. OpenCode called a
scripted local model. Three terminal links resized their PTYs every
three seconds. A build on the same machine held its slot until a local
marker released it.

A PM created a board task and launched implementation and review in
separate worktrees while a webhook started a named captain’s batch in
another repo. The webhook returned 422 for missing input, 202 for three
keys and 200 for a duplicate. One automation fired. All three keys
finished both stages and review on their first attempt, two at a time.
At 37 seconds all 14 turns had completed, the build was still running
and each terminal link answered another request. The build then returned
a five-byte artifact at 38 seconds. No HTTP 503 was observed in this run,
so it gives no evidence about retry after the 64-connection limit.

A separate loopback MCP fixture returned the same empty 503 response
with `Retry-After: 1` on its first read. Managed OpenCode passed HTTP 503
back to the model as a tool error. The scripted model retried that read
1.25 seconds later and got the expected result in the same turn. OpenCode
did not retry automatically. This checks recovery from the response,
without filling the machine’s connection slots.
