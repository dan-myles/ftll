# Construct subjects

Declare a dependency on `ftll.construct` and register a `Subject` in
[the CLI](../cli/subjects.blood). Route its work in the [host layer](../cli/handlers.blood).
Pass the configured data directory to the package. The host implements
`fn handle(subject: str, work: ftll.construct.Work, live: Option<view ftll.construct.Live>, registry: Option<view ftll.store.Db>) -> str fails { ftll.construct.Rejected }`. Reject unknown
names. The optional registry belongs to the calling worker. It is read-only
for context requests and writable within an event delivery. Never retain it.
A subject can set `events_when` to an SQL query returning zero only when
it can safely advance its cursor without processing any events in the batch.
The listener checks this once after reading the log heads. When the query
returns zero, one worker commits those cursors together, excluding sources
already in flight. Query errors leave the cursors for the next tick.
Set `registry_events_only` when every subscribed tag originates in the
Construct. That subject never opens satellite mirrors for event delivery.
This keeps construct independent of the feature packages.

- Keep each migration subject name and its ordered SQL steps stable. For a
  subject without tables, use its package name and an empty steps vector.
  Register additional migration subjects separately. Startup reads
  `subjects.all()` in registration order and migrates before starting jobs.
- List exact command tags in `commands`. Each command has one owner. The
  router checks the request scope before looking up `subjects.owner(tag)`.
  Work.Command carries the original request id, the authenticated client
  device id (None for the owner), and the JSON command. Decode with the
  protocol type and return encoded Reply JSON. Use Rejected for RPC errors.
  Agent tools use their authenticated satellite link for caller resolution.
- List event tags in `events`. Each name from `subjects.listeners(tag)`
  gets Work.Event with source log, sequence and encoded event. Deduplicate
  durable effects by source log and sequence.
- List background tasks in `jobs`. The listener offers each Work.Job once
  per second. The host can register a fixed SQL condition with
  `subjects.job_when(subject, job, condition)?` to skip empty queues. Use
  a condition that includes every recovery state. The listener checks these
  together and still dispatches on query failure. Workers must recheck and
  claim work themselves. The listener skips a tick if the same subject and job are still running.
  Run recovery before starting the listener. Jobs share the bounded handler
  pool and receive Live. Event and job results carry no reply body.
  Keep database claims atomic and network waits outside write transactions.

Pass the registered subjects to `open(path, subjects)` and move them into
`listener.subjects` after `Listener.open(dir, endpoint, name)`. Provide the
host layer for `Handlers` and `std.tasks.PoolTasks` around
`listener.listen(db, mut socket)`. A host with
only core routes can provide `Handlers.Unavailable`, which rejects extensions.
The command JSON includes the request's `kind` discriminator.
The listener delivers committed construct events and mirrored events in
sequence for each subject and source. The first installation starts at the
current registry and mirror cursors. A handler failure leaves that event
pending for the next tick. A crash after the handler commits and before
the cursor advances can repeat an event.

## Handler concurrency contract

The listener accepts up to 4,096 active connections and 64 simultaneous
handshakes. A handshake has five seconds. Registered commands can occupy up to
128 workers, with 16 in flight per authenticated device across all its
connections. Owner links share a single allowance. Cancelled requests hold
their slot until the handler returns. Each result wakes the listener through `std.sys.Waker`. Four readers and one backup worker each own a separate SQLite connection.
Subscription refresh currently runs on the registry owner.

For another role, create an `ftll.link.Host` with `Host.open(socket, limits)`.
Call `host.wait(socket, identity, welcome, deadline)` with a first-byte peek
callback. The deadline uses monotonic nanoseconds. Authenticate each Hello
and call `host.admit` with a refusal or None. Dispatch Message by peer and
wire ID. Send frames with `host.send`. Pause producers when `host.pause(id)`
is true and resume on Drained. On Left, retire every pending operation for
that peer. Release the waker and close the host on shutdown.

- The CLI provides a shareable `Handlers` layer. Each invocation owns its
  work. Never retain borrowed data or a registry connection. Two commands
  from the same link may run at once and finish in either order. Correlate
  results by request ID, never arrival order.
- A command handler may wait on a process, network call or expensive read
  on its worker. Bound waits and finish by returning the encoded reply or
  raising `Rejected`. The transport owns sockets, framing and reply delivery.
  Do not block a connection callback, authentication hook or registry commit.
- Use a separate SQLite connection for a worker's WAL read. Serialize changes
  to the same thread or entity. Claim work and check stored receipts inside
  a short transaction, then release the transaction before external I/O.
  Commit the outcome under the original request ID. A retry must join the
  claim or replay the saved outcome, including errors.
- A disconnect can race a completion. Do not infer that a command did not
  run from a missing reply. Event handlers and background jobs follow the
  same transaction rules and must tolerate replay after restart.

## Live satellite calls

The listener supplies a borrowed `Live` to handler workers. Direct dispatch,
publish and standalone jobs receive None. A worker with `std.sys.Clock` can
call `live.online()?` for a sorted list of active machine names. To send an
encoded ClientRequest, use `live.request(machine, move payload, timeout_ms)?`.
The returned bytes contain a Reply. Use `defer bytes.zeroize()` for sensitive
replies. The worker owns any additional decoded copies. The broker never
writes these requests to the outbox or retries them on a replacement link.
A timeout does not establish whether a satellite applied the command.

`ftll up` binds the Construct before its home satellite can register. For
the first five seconds or until registration, whichever comes first,
the default setup check and immediate messages for that satellite wait.
Messages stay in the caller's in-flight requests, not the offline outbox.
After registration, a lost link gets the usual offline response.

Register incoming satellite request tags in `Subject.uplinks`. The listener
sends `Work.Uplink { machine, generation, caller, tag, json }` after
registration. Use this machine and caller for authorization. The local token
authenticates Caller.Owner. A paired satellite has Caller.Device and its
registration must match the device name. Each request tag has one owner.

Return an encoded reply or raise Rejected. For `config.blob`, authorize the
requested digest against a loadout and return its full path as a plain
string. The broker verifies it against its own blob store and sends the lane
ticket. No file path is sent to the satellite. Subscribe to `config.applied`
for configuration notices and `machine.ready` to send a full snapshot after
registration. Multiple subjects can register `machine.ready`. Both hooks
return an empty string.

The built-in `hub.context` uplink returns project context from the current
thread holder. A host composing captain context may register this tag and
call `ftll.construct.hub_context(db, dir, machine, thread, now)?` for the
project block. Check the requesting machine against the current thread
holder before adding any private captain material.

## Host contributions

Provide a layer of `ftll.construct.Contributions` around `run`. The default
`Contributions.Core` is for standalone use without swarm, captains or chief.
The listener calls `recover` after local recovery and before serving clients.
`fleet` enriches a hub subscription, and `entries` adds decisions before
the queue applies policy and pagination. `answer` owns its transaction for
`chief:`, `choice:`, `ask:`, `autopilot:`, `cleanup:` and `idea:` decisions, including history. `on_return` runs inside the transaction
that stores a new return brief. These operations borrow the owner's
connection and must finish without waiting on a network call.

## Uplink callbacks and response streams

The broker pins a callback to the originating generation whenever an uplink
handler calls `live.request` on its own machine. `live.labels()?` returns the
detected labels of current authenticated machines, keyed by machine ID.

An `executor.mcp` handler can call `live.begin_tail(response)?` with an empty
body and no ticket. This sends the reply immediately. Send bytes with
`live.write_tail(move bytes)?` and close with `live.finish_tail()?`. The
handler then returns an empty string. Writes wait for peer credit and split
at the protocol chunk limit. The broker resets an unfinished stream when
the handler exits, including on error. A replacement link cannot take over
a stream. All three methods need `std.sys.Clock` and can fail with `Rejected`.

## Build logs and blob transfers

Pass the encoded build watch request to
`live.watch_tail(machine, move payload, timeout_ms)?`. Keep the returned
`Reader` across job ticks. `live.read_tail(reader)?` returns a chunk, an
empty chunk when idle, or `.None` at EOF. Call `live.close_tail(reader)?`
to abandon it. A reset or a change of connection fails the read. Reopen
from the last consumed offset. These calls need `std.sys.Clock`.

Use `live.receive_blob(dir, source, blob, size)?` to fetch into the construct
store, `live.send_blob(dir, target, blob, size)?` to upload from it, and
`live.carry(dir, source, target, blob, size)?` for both. Pass the construct
data directory and machine IDs. These methods also need `std.sys.Fs`,
`std.sys.Random` and `ftll.link.OpenSsl`. They verify size and SHA-256
before publication and require the target to acknowledge the upload.

## Agent subscriptions and terminals

Check the tool caller's reach before invoking these methods. Terminal creation
or input requires operate access. Use `live.attach_terminal(machine, move payload,
timeout_ms)?` for the reply and a reader. Use `live.read_tail(reader)?`,
`live.write_terminal(reader, move bytes, timeout_ms)?` and
`live.close_tail(reader)?` on this connection.

`live.collect(machine, id, request, timeout_ms, limit)?` takes a
`SubscribeLive` or `SubscribeGrep` plain request. It unsubscribes after the
first Git status, a final grep batch, the grep line limit or the deadline.
It returns complete batches, so trim the final batch at the tool's limit.

Provide `Startup.recover(db, dir)` for host migrations that must run just
after the database opens. It runs under the directory lock before core
recovery and network binding. A rejection aborts startup.

## Project creation and concurrent delivery

A satellite can answer `placement.project_add` before sending its log event.
The listener holds that reply while it processes other links. It looks for
the requested machine in the merged checkouts, including when the project
already exists elsewhere. It uses the remaining request timeout, reserving
10 ms for delivery. Other project and thread replies keep the five-second
wait. A timeout or disconnect still requires retrying with the original
request ID.

For each group of clients refreshed together, the listener resolves each
thread once, including any transfer pin, and reads each mirror through a connection
owned by the listener. Each subscriber retains its own log, cursor and
request ID. A lagging subscriber replays its own range. The listener reuses
one small decoded event for clients following the same thread at the same
cursor and checks the upstream stream ID before routing Git or grep updates.
Routing, cursors used for sharing and decoded events expire at the end of
the tick. Connections remain open for ingestion and later reads. The owner
closes them before a remirror, registration or disconnect. Generation checks
still run for every batch.

### Loopback load check

Use a disposable TCP Construct and satellite with the file keychain. Follow
one thread from 100 local clients with distinct subscription IDs. Stop
reading on an extra subscriber with a 1 KiB receive buffer. Open 50 silent
TCP connections and leave a separate command handler asleep for five seconds
in a measurement build. Rename the thread repeatedly from another connection,
waiting for all 100 readers to see each title in order. Measure from the
satellite proxy forwarding `thread.titled` to socket readiness at each reader.
Use monotonic time for elapsed latency and the Construct process's user plus
system CPU from `proc_pid_rusage` for CPU cost. This includes other Construct
work during delivery. Restrict the overlap sample to the first 4.85 seconds
after a 50 ms warmup, before the silent handshake deadlines.

Three release runs on the shared build machine delivered 800, 1,200 and 400
renames in order to every reader. The last two checked every subscription ID.
The delayed handler was a disposable build change that slept before processing
one fleet release request.

| Renames during overlap | Median elapsed | p95 elapsed | Median CPU | p95 CPU | RSS before / after disconnect |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 157 | 7.15 ms | 26.13 ms | 3.60 ms | 4.73 ms | 44.6 / 33.3 MiB |
| 180 | 5.11 ms | 42.16 ms | 3.64 ms | 5.37 ms | 39.4 / 38.3 MiB |
| 213 | 4.27 ms | 20.54 ms | 3.27 ms | 4.57 ms | 43.8 / 41.1 MiB |

RSS was sampled after setup and again 6, 12 and 60 seconds after
disconnect, respectively. On the last run it stayed between 40.9 and 41.2 MiB
throughout the final 25 seconds. The 5 ms p95 goal remains open. The non-reading client stopped
consuming events, but these runs did not establish that its OS send buffer
filled or that the 2 MiB application queue reached its limit.

For the checkout race, use the project-add and immediate trust steps from
the mid-answer recovery probe on fresh data. Five starts with 40 pairs each
had no refusals. Holding back only the satellite's project-added event for
6.5 seconds reproduced nine refusals with the old five-second wait. With the
longer placement wait, three delayed and 50 ordinary pairs all succeeded on
the first attempt with a 60-second request timeout.
