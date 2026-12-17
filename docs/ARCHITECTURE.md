# Architecture

One machine runs the construct, the AI that manages the fleet’s projects, captains and configuration.
Satellites run agents on each machine ([COMMANDER.md](COMMANDER.md)). Both roles exist in the `ftll`
binary. The construct keeps a registry of its satellites and a mirror of each one's log, serves
clients from it, and routes their commands to the satellite that owns the thread or project (unit
C4b), queueing them for an offline one when asked. `ftll up` runs both roles in one process.

## Layers

```text
native/apps/desktop (ftll-desktop), native/apps/web,   Rune hosts. No logic of their own.
native/apps/mobile
        │
native/crates/ftll-ui                           State, views, scenes. Reaches machines only through ftll-client.
        │
native/crates/ftll-client                       One link to a machine: resume, resend, blobs, and the state fold.
        │
native/crates/ftll-link                         Machine links: transports (memory, TCP, stdio, iroh), symmetric
        │                                framing, reconnect with backoff, lanes. Used by apps and roles.
native/crates/ftll-protocol                     The contract. Versioned JSON payloads, transport-agnostic.

native/apps/cli (ftll)                          The headless binary: `ftll up`, `ftll satellite`, `ftll construct`,
        │                                `ftll doctor`.
native/crates/ftll-commander                    The construct role, a library: the machine registry, a mirror of
        │                                every satellite's log, routing, placement and the outbox.
        │                                Never depends on a backend.
native/crates/ftll-satellite                    The satellite role, a library: owns everything on its machine.
        │                    \           Serves apps over ftll-link and dials its construct.
native/crates/ftll-store                 native/crates/ftll-backend      The event log and projections; the Backend trait.
native/crates/ftll-mcp                          │               The agents' MCP server; both roles use it.
native/crates/ftll-otlp                         │               OpenTelemetry to a receiver on this machine,
                                         │               when the user sets one; `ftll up` and the
                                         │               construct use it. On Unix the sender samples
                                         │               CPU time, peak resident memory and space
                                         │               available on the data volume every 30 s.
                                         │
                                  native/crates/ftll-opencode, (later) others   Each drives one agent harness.

native/crates/ftll-design                       The design system and its gallery.
native/crates/ftll-testkit                      Dev-only: scripted backend, test client, a Fleet of child `ftll`s
                                         (a construct and satellites, scripted ones included).
```

Dependencies point down only. Hosts depend on `ftll-ui` and pick a connection from `ftll-client`;
`ftll-ui` never depends on a role or a backend; backends never depend on each other. `native/apps/cli`
depends on the roles; `ftll-satellite` depends on `ftll-store`, `ftll-link` and the backends;
`ftll-client` and the roles share `ftll-link`, which depends only on `ftll-protocol`. The construct
(`ftll-commander`, later) depends on `ftll-store`, `ftll-link` and `ftll-mcp` and never on a backend crate,
which is how "the construct never runs a model" is enforced by the build.

## Rules that keep multi-machine cheap

1. **The UI never touches the machine.** No `std::fs`, git or process calls in `ftll-ui` or the hosts.
   Everything goes through the protocol, including on the local machine: to the construct once it
   exists, to `ftll up`'s satellite until then. `ftll-client` is the one place an app reaches a
   machine: it connects, and starts the local `ftll up` when none answers.
2. **The protocol assumes a network.** Every connection starts with a version handshake. Events carry a
   `Seq` from the daemon's log, and clients resume from the last one they saw.
3. **A satellite is an environment.** Checkouts, threads and accounts belong to one machine. The
   construct merges every satellite into one view, so the app holds one connection
   ([COMMANDER.md](COMMANDER.md) section 1.3).
4. **Bulk data gets its own stream.** Terminals and large diffs must not hold up chat events.

## Protocol

`ftll-protocol` is one module per subject, so new work adds to its own file:

| Module | Holds |
| --- | --- |
| `link` | The link framing (`FTLL-LINK/1`): frame kinds, `Hello`/`Welcome` (role, name, frame limit; the acceptor's machine and log), refusals, roles |
| `lane` | Lane tickets and kinds, `BlobId` (SHA-256 hex), the window and chunk sizes, `MAX_BLOB` |
| `rpc` | What rides a link: `ClientRequest { id, request }` as a link request answered by one `Reply` or `RpcError`, and `Notification::Stream` items per subscription; `blob.get`/`blob.put` |
| `ids` | `Seq`, `LogId` and one id type per entity |
| `model` | `Project`, `Thread`, `Run`, `TurnItem` and its `TurnItemBody` union (after T3 Code's `OrchestrationV2TurnItem`) |
| `command` | Client → daemon commands (`project.add`, `project.list`, `thread.create`, `message.send`, `run.interrupt`, `approval.respond`, `question.respond`, `thread.runtime_mode.set`, `runtime_mode.default.set`, `thread.grant.revoke`, `project.trust.set`, and the composer's) and their `Reply`s |
| `composer` | Attachments, delivery while a run goes (queue or steer), queued messages, models, slash commands, workspace file matches, context usage |
| `event` | Domain events as stored in the log, and which stream carries each |
| `shell` | The sidebar stream's snapshot: every project and thread |
| `thread` | One thread's snapshot: its runs and items |
| `sidebar` | Where threads and projects sit (shelf, rank, unread; pinned, archived, scratch), the rules both sides apply to them, and search hits |
| `git` | Where a thread works (`Workspace`, `WorkspaceChoice` on `thread.create`), its `GitStatus` (on the thread stream as `StreamItem::Git`), branches, worktrees, diff kinds and commits; `git.*` commands (protocol 8). Git actions and pull requests: `git.message`, `git.action`, `git.forge`, `git.pr_*`, `ThreadPr` on `Thread::pr` with the `thread.pr_*` events (protocol 16) |
| `settings` | Every setting as data (`DEFS`: type, default, device or construct scope, where it may be overridden, what reads it), values with the override chain (project, then machine, then everywhere, then the default), search, `settings.*` commands, and `MachineSettings` in each config bundle (protocol 27) |
| `provider` | One machine's providers, accounts and models as its harness reports them, and its own sign-in flow: `provider.*`, forwarded by the construct to the machine named (protocol 27) |
| `repo` | A repository's own config (`ftll.json`, else `t3.json`) and its scripts' runs with their ports; clone jobs; `scripts.*`, `clone.*`, `git.pull`, `git.init`, `git.restore_plan`, `git.restore`, `git.restore_undo` (protocol 43) |
| `terminal` | Terminal ids and sizes, `TerminalInfo`, the frames on a terminal's lane (output, reset with a mode preamble, resize, exit, close) and their bounds; `terminal_*` requests (protocol 15) |
| `fleet` | Build and device hosts (F1, [FLEET.md](FLEET.md)): labels and their matching, each machine's roles from the `fleet.*` settings, builds, artifacts and device leases (protocol 92) |
| `build` | Builds (F2, [FLEET.md](FLEET.md) §3): a build's `Spec` and its bounds, label requirements (`key`, `key=value`, `key>=version`) and their matching, and the `build.*` steps a construct sends the machine with a thread's code and the host (protocol 94) |
| `files` | A workspace's files by `Scope` (a thread's checkout or a project's folder): `files.list`, `files.read` (text, image, or a refusal for binary and large files), `files.write` (only over the hash it was read with), `files.find` (fuzzy, from the machine's index), `files.editors` and `files.open` ("Open in" on the machine that has the file); content search as `subscribe_grep` with `StreamItem::Grep` batches |

A request id is chosen by the client and unique across reconnects. The daemon runs each command's
request id once and stores its outcome, error or reply, so a command resent after a reconnect, even
while the first attempt is still running, gets the first outcome instead of doing the work twice.
`run.interrupt` names the run it stops, so a replay can't stop a later one (protocol 3). `message.send` replies
once the run is durably recorded; a backend failure after that shows as a failed run with an error
item.

A subscription (`subscribe_shell`, `subscribe_thread`) answers with a snapshot, or with only the
events after `after` when that cursor belongs to this log. `Welcome.log` names the log; a client
whose cursors came from another log (wiped data, another machine) drops them.

### Links and lanes

Apps, satellites and the construct talk over `ftll-link` (protocol 10). A link is one byte stream
(TCP, a satellite's stdin and stdout over SSH, in-memory for `ftll up` once it runs both roles)
carrying length-prefixed frames after the `FTLL-LINK/1` preamble. The dialer's `Hello` names its
role. A satellite takes `client` links and dials its construct itself; the construct takes `client`
and `satellite` links. Both refuse other versions.

Trust ([COMMANDER.md](COMMANDER.md) §2.2): the construct's one port takes TLS 1.3 from anywhere and
plaintext from loopback, told apart by the first byte. It has a self-signed certificate whose
SHA-256 is its identity; devices pin it from a pairing link (`ftll pair`, `ftll join`). `Hello.auth`
carries a credential: `local:` (the token in `~/.ftll/commander/local.token`, mode 0600, accepted
only from this machine), `token:` (a paired device), `code:` (a one-time pairing code with the
token the device made) or `ask:` (wait for a person to approve). The construct stores only hashes.
Clients carry `read`, `operate` or `admin` scopes, checked on every request; satellites may
register only as the machine they paired as: a satellite names its machine in `Hello`, one paired
as another is refused at the handshake (`Machine`, protocol 153) and stops dialing, and registration
checks the same again. In-memory links need nothing.

Over iroh (the default for other machines, unit N1) a link is one QUIC connection dialed by the
construct's Ed25519 key, ALPN `ftll/1`: the first stream carries the frames, and each lane is a QUIC
stream of its own. QUIC proves both keys, so the key replaces the certificate fingerprint; a device
is bound to its key, and a revoked key is refused right after the QUIC handshake. The relay is the
construct's own (`--relay auto`, its default, picks it when other machines can reach the construct
and n0's public relays when they can't); see [COMMANDER.md](COMMANDER.md) §2.2.
Each `ClientRequest` is a link request: the link's own request id correlates the reply on that link,
while the `RequestId` inside stays the idempotency key across links. Each request has a deadline;
`ftll-client` sends a command again under the same `RequestId` when its deadline passes, which the
satellite joins to the first attempt. Subscription items are link notifications, sent after the
subscribe's reply. Keepalive pings close a link that goes quiet.

Bulk bytes ride **lanes** on the same stream with per-lane credit, so a transfer never delays a
control frame by more than one 64 KB chunk. Today's use is blobs: `blob.put` (the app opens a lane;
the satellite hashes the bytes into `blobs/tmp/` and moves them to `blobs/<sha256>` only when size and
hash match) and `blob.get` (the satellite opens a lane and streams the file). A 100 MB blob moving
while a reply streams keeps chat delta p99 under 5 ms (`ftll-testkit/tests/it/link_latency.rs`).

`ftll-client` keeps its link up with `ftll-link`'s `Reconnect` (jittered backoff from 200 ms to 5 s)
and, on every new link, resubscribes from its cursors, resends unanswered commands and restarts
unfinished blob transfers. An app that still speaks JSON lines gets a JSON goodbye telling it to
update.

## Binaries

| Binary | Crate | What |
| --- | --- | --- |
| `ftll` | `native/apps/cli` | The headless binary. `ftll satellite [--stdio] [--port N] [--data-dir D] [--name N] [--commander ADDR]` runs a satellite, dialing a construct when given one; `ftll construct [--listen ADDR] [--port N] [--data-dir D] [--name N]` runs a construct (data in `~/.ftll/commander`); `ftll up` runs everything this machine runs (only its satellite until the construct lands, on port 7420); `ftll doctor` checks OpenCode, the data folder and the port; `ftll --version`. `ftll --watchdog` is a mode only a satellite starts. |
| `ftll-desktop` | `native/apps/desktop` | The Rune app. |

`ftll satellite --port 0` picks a free port and prints `ftll satellite listening on ADDR` on stdout
once it listens. `--stdio` registers with the construct on the other end of stdin and stdout (a
construct starts it over SSH, `ftll machines add --ssh`), logs to stderr, and stops when stdin
closes. `ftlld`, the old daemon binary, is retired; its data folder opens as it is
(the files keep their names, `ftlld.sqlite` and `ftlld.lock`).

## Construct

`native/crates/ftll-commander`, by subject ([COMMANDER.md](COMMANDER.md) §1.3, §2.1, §2.3):

| Module | Owns |
| --- | --- |
| `config` | Flags, environment and the data folder (`~/.ftll/commander`) |
| `auth` | Who may link and what they may do: TLS on the shared port, the local token, devices and pairing codes (hashes only, a `trust` subject in `commander.sqlite`), scopes per request, approval and revocation that closes live links |
| `listen` | `--listen loopback|lan|ADDR`: the addresses bound, and the one pairing links name |
| `network` | iroh beside TCP: the endpoint, `--transport`, `--relay auto|commander|n0|URL|off` and its re-checks, each link's route (direct, LAN, relayed and by whom) |
| `relay` | The construct's own iroh relay, in process: HTTPS with the construct's key, QUIC address discovery, only its own devices admitted |
| `core` | All state and every change to it, synchronous SQLite behind one lock on the blocking pool: the construct's log (`commander.sqlite`), the mirrors, the thread directory, and which link generation may feed each mirror |
| `registry` | Machines from the `machine.*` events: id, name, OS, build, log, online or offline with last seen; load from heartbeats, in memory |
| `transfer` | Thread transfer (H9): `thread.move` driven step by step with receipts, the pins that keep a moving thread on one machine, blobs carried between satellites, rollback ([COMMANDER.md](COMMANDER.md) §2.4) |
| `build` | Builds (F2, [FLEET.md](FLEET.md) §3): the queue (`build` subject: submit, place on a free slot of a matching host, cancel, each one transaction), a driver per placed build (sync, start, the log lane, lost hosts), the last megabyte of each log, and `ftll_build` |
| `mirror` | One satellite log's mirror (`mirrors/<log>.sqlite`): the same events at the same seqs, folded into the same projections (`ftll_store::Append::mirror`) |
| `server` | The listener; clients (shell and thread subscriptions served from the construct's log and the mirrors) and satellites (registration, `subscribe_log` from the mirror's cursor, batched ingest, heartbeats, going offline) |

- **The feed.** A satellite registers on every link; the construct subscribes to its log after
  the mirror's last seq and mirrors what arrives in batches (whatever came in while the last batch
  was written). Only a machine's newest link may feed its mirror, so an old link still draining
  can't leave a gap behind the new one. A wiped satellite (a new log) gets a new mirror; the old
  one stays readable.
- **The shell.** Satellite shell events are re-emitted (`Append::relay`) into the construct's log
  with its own seqs, so a client's sidebar is one stream across machines; a shell snapshot is the
  union of the mirrors' projections. A batch is mirrored, then relayed, under one lock; a crash
  between the two commits is finished when the construct next opens, before it serves anything.
- **Threads** are served from the mirror in the satellite's seq space, also while it is offline;
  `ThreadSnapshot.log` names the log.
- The deterministic mirror simulation (`native/crates/ftll-commander/tests/it/mirror_simulation.rs`, same knobs as
  the satellite's) drops and re-links satellites, restarts and crashes the construct, wipes
  satellites and follows threads and the shell through it all.

## Satellite

`native/crates/ftll-satellite`, by subject:

| Module | Owns |
| --- | --- |
| `config` | Flags, environment and the data folder |
| `server` | Links on loopback TCP (or one stdio stream), the role check, requests, subscriptions that replay from a cursor then follow live events, and blobs on lanes (`server/blobs.rs`) |
| `store` | The satellite's database (`~/.ftll/ftlld.sqlite`, or `FTLL_DATA_DIR`): `ftll-store`'s log with the satellite's own tables (backend sessions, item keys, message refs; the composer's queue with its attachment bytes, outbox, usage, session starts and attachment blobs, step 6) as its own migration subject. Composer events change those tables in `Store::append`, before the log's projections, which delete the items they refer to. A thread's backend session is the `thread.session_bound` event (written for `Batch.session`), and a move's hold is `thread.frozen` and `thread.thawed`: the `sessions` and `transfer_out` rows follow those events only (protocol 154). A thread's composer state as clients see it (queue, usage, session start, undelivered messages) is one fold, `ftll_protocol::ComposerState`, projected by `ftll-store` (log step 4, `thread_composer`), so the construct's mirror serves it the same as the satellite and the app |
| `orchestrator` | Commands and backend events in, events out. The only writer; appends and publishes under one lock, on Tokio's blocking pool, so subscribers see log order and async workers never wait on SQLite. Backend events are applied in batches |
| `projects`, `threads` | Domain rules: folder resolution, ids, how a run's open items close |
| `orchestrator::activity` | The satellite sends a running thread's current activity over the shell stream at most once a second. The line fits 60 characters and can include a file name or a known command. It leaves recency alone and clears when the thread waits for you or the run ends. |
| `approvals` | FTLL's permission policy. Each request an agent raises is decided while its event is recorded, under the thread's mode and grants as they stand then (`policy`, a port of OpenCode's pattern matcher). An allowed one is answered by a pool of at most 16 workers, never by the event consumer; one the backend won't take shows as a card. A card already shown is answered only by the user, or by a grant the user makes that covers it; a mode change decides the next requests. Answers to a card run one at a time per request; a repeat is accepted, and one nobody waits for any more is expired. An "always allow" is "once" to OpenCode and a grant FTLL keeps, made once the answer went through (its echo can come first). Also the thread status while it waits on the user, and whether a project's own config may run (`project_config`) |
| `backends` | Starting the agent backends (`opencode serve`) |
| `manage` | Thread and project management: rename and titles, shelves, order, unread, delete, fork, search, scratch folders, and a timer that wakes snoozed threads and settles idle ones |
| `git` | Source control: status pushed to thread subscriptions, branches, per-thread worktrees, checkpoints and diffs (below) |
| `uplink` | Dialing the construct with backoff, registering, serving it the log (`subscribe_log`) and a load heartbeat |
| `terminal` | Integrated terminals: a PTY per terminal in its thread's workspace, bounded history, attaches on lanes (below) |
| `queue`, `attachments` | The composer: messages held until a run completes, attachments checked and resolved on this machine; its `@` file search is `files` below |
| `files` | Workspace files (below): the tree, reads, small saves, the one file index (Go to file and the composer's `@` both search it), content search and "Open in" |
| `scripts` | A repository's scripts in a thread's terminals (`script-<id>`), only once its project is trusted; setup on worktree create, settle scripts as turns end, the ports a running one listens on (`scripts/ports.rs`) |
| `transfer` | Thread transfer (H9), this machine's side: freeze, export (manifest and git bundle), import (worktree, `thread.imported`, the session or a handoff brief), release, thaw and abandon |
| `build` | Builds (F2): as the machine with a thread's code, its tree as blobs (commit, binary dirty diff, untracked files packed), thin bundles and artifacts placed back; as a build host, a bare mirror and slot work trees per project, each build's run in its own process group with its log, artifacts and stop |
| `clone` | Clones as jobs on this machine: progress read from `git clone --progress`, cancel by process group, the folder reserved first and removed on failure, jobs a restart cut short ended (`clone_jobs`) |

- **Event log** (`native/crates/ftll-store`): every change is an event appended with a `Seq`, and the
  projections it changes are written in the same transaction (`Store::begin` → `Append`), with any
  rows of a role's own. The projections of projects, threads, runs and items, streamed text
  (`item_text`, one row per append), search and command outcomes live there so every role folds
  the same way; the construct's mirrors reuse them.
- **Migrations per subject**: `schema_versions (subject, version)`. Each subject (`log` in
  `ftll-store`, `satellite` in `ftll-satellite`, `commander` in `ftll-commander`, later its hub's) owns its
  tables and an ordered list of steps that never change once on main. A database from before
  subjects (`PRAGMA user_version` 1 to 4) maps onto each subject's version once, in place, and then
  carries `user_version` 100, which older builds refuse. Snapshots come from the projections; replays come from the log.
  The UI's state is a fold over the same events (`ftll_client::Store`), which gives reconnect,
  scrollback and multi-window sync.
- **Search**: FTS5 indexes of thread titles (with the branch and pull request) and finished
  messages, kept as projections in the same transaction as the events that change them, on every
  satellite and in every construct mirror. A message is indexed once, when it stops streaming, so
  text deltas never touch it. A search scores the newest 500 matching titles by bm25 and takes the
  newest 1000 matching messages, then marks the matched words and cuts excerpts in Rust for only
  the hits it returns, on its own read-only connection; a newer search on the same channel stops
  it. The construct searches every mirror at once (`ftll-commander/src/search`).
- **Forks across a clear**: a fork from before the thread's last `/clear` is refused (the fresh
  session never had those turns, and their ids are gone), and the transcript offers none there.
- **Forks**: the daemon mints the backend's id for each user message before sending it
  (`Backend::new_message_ref`, OpenCode's ascending `msg_` format), stores it in `message_refs` in
  the same commit as the message, and sends the prompt under it. It also records the ids a backend
  gives a fork's copies. A fork names the messages it
  keeps and the ones after its cut; the backend checks them against its own history and refuses
  rather than guess.
- **Runs**: `message.send` records the run and the user's message, then hands the text to the
  backend. Backend events become item upserts and text appends. Each backend item key is stored with
  its item (`item_keys`), so an item that arrives twice, read back after a dropped stream and then
  live, lands on the same item, also across restarts. A closed item never reopens or grows, and
  settled content that arrives after its run ended joins that run. Every backend event names its
  run, and the daemon ends only the run an end names. A run the backend starts itself while a
  user's run waits for its message to be taken shows at once (its asks need answers); the user's
  run waits beside it and is the active run again once it ends. A thread is idle once no run of
  it is going. A daemon that starts
  with runs still open ends them as interrupted, so nothing stays "running" after a crash.
- **Composer**: a message sent while a run goes either waits in the thread's queue (held by the
  daemon, sent when the run completes; Stop or a failure leaves it waiting) or is steered into the
  run (OpenCode's `delivery: "steer"`), which the session's task sends straight away without
  starting a run. Starting a run and steering stay separate intents down to the session's task:
  a message meant to start a run that finds OpenCode busy with work of its own isn't sent. It
  goes back to the head of the queue, linked to its transcript item and outbox row, which keep
  their place, run, message id and bytes (clients show it in the queue while it waits), with
  whether it may already have reached OpenCode. It then goes like any queued message, as a replay
  if it may have arrived (and then can't be edited): when the run completes, with Send now, or at
  startup if its run had completed. Removed from the queue, it stays in the transcript as
  discarded if it may have arrived, and goes entirely if it never did. A rewind past it turns it
  into an ordinary queued message that keeps its bytes. After a `/clear` it goes as a new message
  of the new session, after the clear, and the original stays in the old one (discarded, or
  withdrawn if never sent). One whose link broke is refused, never sent without its bytes. A
  refusal of a replay leaves the message unconfirmed: only a message never sent before is "not
  delivered". Queued attachments live in their own table, not the event log.
- **Composer on busy periods**: every prompt, command and compaction names the daemon's run, and
  every prompt goes under the id `Backend::new_message_ref` minted (the one stored in the
  outbox and used for rewind and `inbox.delivered`); `Backend::send` takes it beside the prompt.
  A start meeting an open period is `Busy`. A steer joins only the open period of the run it was
  sent for, never one being stopped or one whose server died; anything else is `Busy`, and the
  message goes back to the queue. A steer OpenCode hasn't taken when its period ends starts a
  period of its own, which goes on as the same run. A Stop withdraws steers not yet taken before
  it interrupts, waiting for the answer to any still on its way. If Stop withdraws the first
  steer but OpenCode takes a later one, that steer carries on the same run, even across a
  stream gap. A command or a compaction carries no id OpenCode
  echoes, so the first period to open after it is admitted is its run. A replayed prompt OpenCode
  admits again is read back to its id: taken before in a period that has ended, that period's
  work goes to the replay's run. On `Busy` the daemon's run stays going, marked unsent, standing
  in for the backend's own period: it ends (`STOOD_IN`, no Stop needed) when that period shows or
  ends, or after 30 s with no news; how the backend's period ended decides whether the queue goes
  on. A Stop before a prompt went out is "not sent" (`Cancelled`); a prompt whose server died
  before answering is "delivery unconfirmed" (`InDoubt`); either way the backend ends the run.
  A message OpenCode admitted but never took (a Stop withdrew it, or it died with its server) is
  reported as `NotTaken`, and shows undelivered again with Retry and Discard. Nothing is left in
  OpenCode's inbox with nothing to run it: a prompt held across a server's death, or a steer a
  period handed on that ended before taking it, is sent again under its id to wake the session
  (OpenCode answers with the first admission); a steer whose run has ended, or a prompt the user
  stopped, is withdrawn (`Backend::withdraw`) and reported `NotTaken`. A message the daemon takes
  back into its queue or discards while OpenCode may still hold it is withdrawn too: at startup
  for rows that failed, were discarded or wait in the queue, on Discard, on removing a queued
  message that may have arrived, and when a message returns to the queue.
- **Follow-ups for sibling units**: transcript search and thread forks must account for
  `queue.returned` (an item that waits in the queue, linked by `QueuedMessage.item`) when they
  integrate, with the Sidebar rebase; a fork copies blobs with `Store::copy_item_blobs` inside its
  own transaction.
- **One thread, one composer command at a time**: sends, queue edits, `/clear`, rewind and
  compaction each hold their thread's gate across backend calls, and whether a message queues,
  runs or steers is one transaction. The transaction that admits a message also writes it, with
  its attachments resolved and a message id in the backend's format, to the outbox. Once the
  backend admits it, the row is marked sent and kept until the run it went in ends (cleared by
  run): the backend may yet not take it (`NotTaken`), and a restart before then sends it again,
  unless the user stopped that run (`stopped`), in which case it shows undelivered instead. If delivery fails, the row stays, marked failed and shown under the
  message, until the user retries it (same id, so it can't arrive twice) or discards it. A failure
  is "not delivered" only when the backend answered no (OpenCode's 4xx); a send that broke off is
  "unconfirmed", since the backend may have it. Retrying puts the row back to waiting, starts its
  run and keeps the receipt in one transaction, so a crash before the send leaves it for recovery.
  A discarded row stays, marked, so the message shows as given up on and offers no rewind. Every
  prompt passes one pre-dispatch step (`before_dispatch`) first, where the thread's permissions
  are applied.
- **Recovery after a restart**: a thread with outbox rows is recovered the first time its gate
  is taken, by the startup task or by the user's next command for it, so nothing new reaches the
  thread before what was admitted earlier. Recovery drops rows whose message was rewound or whose
  session was replaced and sends the rest in order. OpenCode deduplicates by message id
  (409 `PromptConflictError` counts as sent). If the interrupted run already showed backend
  work, FTLL reserves a replay run privately until OpenCode reports what happened. When the
  server died mid-period, the original run keeps its prompt and output, stays Interrupted
  and offers Resume. FTLL releases the reservation without publishing another run or error.
  While the read is pending, steers and late child updates keep a visible owner. A replay
  that does start moves its prompts into the new run in the same transaction.
  A user message alone is only evidence of admission. With no work previously shown, a dead
  period still fails. A completion or explicit failure OpenCode recorded while the satellite was down
  goes to the replay run as Completed or Failed, along with the prompt and output. Recovery visits
  threads in the order their rows were written, so a restart replays the same way every time.
  Sessions known from before are read back once, for what changed while no daemon listened.
  That read picks up from the session's checkpoint (`BackendEventKind::Checkpoint`): how far the
  backend had told it, kept in `sessions.mark` with the events it follows (an empty mark for a
  session FTLL just started; none for one from before marks, whose stored work reads as history).
  A period's checkpoint goes out before its run's end, so a crash between the two ends the run as
  restarted rather than telling the period twice; one told twice all the same leaves what was shown
  where it is. On a server FTLL started, the read cuts what it finds at that start: a period the
  restart killed ends there. Work stored after that belongs to later periods. A period told from
  history is `RunRecovered`, not work keeping OpenCode busy now: a run standing in for that work
  stays, and a prompt waiting to go isn't turned away. One that took a prompt of ours waiting to
  go again (a replay) is that prompt's run; one that took it after another prompt (steered in) is
  the first prompt's, and ours joins it. With no backend (`--no-opencode`), the rows are marked
  unconfirmed instead, with Retry and Discard, and no run is reserved.
- **Attachments stay in the project**: a path is mapped into the project by file identity (so a
  symlinked or differently cased spelling of the project counts), then opened through a `cap-std`
  directory on the project folder, which refuses anything that leads outside it, symlinks
  included. Files are read once, no further than the message's remaining byte budget, and go as
  bytes. Folders are not attached: the prompt names them by their project-relative path, and the
  agent reads them with its own tools under the thread's permissions. Attachment bytes are stored
  as raw blobs written in place and belong to their message, going when it does. A fork that
  copies a message to a new id gives it its own copy with `Store::copy_item_blobs`.
- **No bytes in transcripts**: snapshots and events name attachments (name, type, size) and never
  carry their bytes. A preview asks for one attachment with `attachment.read`, which is never kept
  as a receipt. A message's attachments travel inline in its command (moving them to blobs on
  lanes is a follow-up), so a satellite takes link frames up to 80 MB
  (`composer::MAX_FRAME_BYTES`); a command too large for any link fails on its own. A thread whose
  subscription is refused shows why it can't be loaded, with Try again.
- **Known gap, snapshot size**: a thread's snapshot is sent whole. A transcript long enough to
  pass 80 MB can't be opened; paging snapshots is a follow-up (C2).
- **Known gap, rewind**: rewinding calls the backend, then records the result. A crash between the
  two leaves the transcript showing messages the agent's session no longer has. Rewind keeps the
  workspace's files either way (`files: false`); a durable intent, reconciled before the thread's
  next message, is a follow-up.
- **Backends**: one `opencode serve` per daemon, started with a password generated per process.
  Each thread keeps its OpenCode session, so a conversation continues across daemon restarts.
- **One satellite per data folder**: it holds `ftlld.lock` there while it runs. `opencode serve`
  runs under `ftll --watchdog`, a mode of the `ftll` binary: it starts the server as the leader of
  a new process group and, when the daemon's pipe closes (however the daemon ends, SIGKILL
  included) or the server exits, stops the whole group, TERM then KILL, until nothing is left, then
  exits. No shell is involved. `opencode.pid` records the server by pid and start time, and a
  daemon that finds that very process still running stops its group before starting its own. If
  the server exits while the daemon runs, the runs it was executing fail with an error item and a
  new server starts with backoff once the old group is gone.
- **MCP server** (planned, unit C7): FTLL's agent-facing tools, hosted by the satellite and attached
  to every session; hub and captain tools are forwarded to the construct. Every backend speaks MCP,
  so a tool written once works everywhere.

### Git

`native/crates/ftll-satellite/src/git` runs the `git` CLI (`run`: `tokio::process`, a deadline per call,
an output cap, no prompts, `GIT_OPTIONAL_LOCKS=0`, `core.quotePath=false`) rather than `gix`:
worktree add and remove, rename detection and porcelain status with ahead and behind all behave as
in the user's terminal, with their config, hooks and helpers, and git's own locks keep FTLL safe
beside an agent using git in the same checkout. What git prints is read by pure parsers (`parse`).

- **Where a thread works.** A thread has an optional `workspace`, fixed at `thread.create`: its
  project's folder, a new worktree, or a worktree the project already has. A new one is
  `<data>/worktrees/<project>/<slug of the title>` on branch `<prefix><slug>` (`ftll/` by default,
  `FTLL_BRANCH_PREFIX`), made from the project's current branch, before the backend session starts
  in it. The branch records the request id (`branch.<name>.ftllrequest`) before the worktree is
  made, so a retry after a crash finds and uses what the first attempt made. Every command names a
  thread, never a path: the satellite resolves the folder, checks it still resolves to itself
  (no symlink swapped in) and is still a worktree of the project's repository, then runs git there.
- **Changes are serialized per repository** (by its common git folder) and re-check state under
  the lock: a switch or branch refuses uncommitted changes to tracked files, and refuses while
  another thread is working in the same checkout. A new thread holds the lock from making or
  choosing its worktree until the thread is recorded, so a removal can't race it. Removing a
  worktree refuses uncommitted changes unless forced, and refuses while another thread works there.
  Read-only commands (`git.refs`, `git.diff`, `git.commits`, `git.worktrees`, `git.refresh`) store
  no receipt; changes are idempotent by request id like every command.
- **Git actions** (`git/actions.rs`). `git.message` asks the thread's backend for a commit message
  and a pull request's text (`Backend::generate_text`, behind `Capabilities::generate_text`; the
  model sees the conversation and the diff), and runs nothing: the app's sheet shows them for
  editing, and only `git.action` runs commit, push and open a pull request, in that order, under
  the repository's lock. Each step re-reads the status there and is skipped when its work is done
  (nothing to commit, nothing to push, a pull request already open for the branch), so a retry
  after a crash finishes the action and a second click can't double it. An action that opens a
  pull request checks the forge sign-in before it commits.
  A commit with `paths` includes only those files and leaves other staged changes in the index.
  The read-only `git.push_preview` compares HEAD with the local tracking ref and returns the
  latest 20 outgoing commits, the total and a digest. A push with `reviewed` checks the digest
  under the same lock and sends the reviewed commit. A changed branch, tip or destination
  requires another review.
- **Push hooks** (`git/hooks.rs`). Before a combined action commits, or Publish creates a repository,
  the satellite checks executable push hooks and configured hook commands. The app asks in the
  action sheet. For a thread's Git tool below Full access, the construct waits for the user's
  decision in the Inbox. A client with operate access can expand a hook to read a bounded preview.
  The satellite checks the digest again before the push. Always stores each approved fingerprint
  against the project on that satellite. Skip applies to this push only. Git runs approved file
  copies in a temporary directory, so scripts that depend on adjacent files need those files in
  the checkout or the supported Husky layout.
- **Pull requests** (`git/forge.rs`, `git/gitlab.rs`, `git/pr.rs`). The satellite checks the
  checkout's remote before checking sign-in. For GitHub, sign in on the Construct with
  `gh auth login` or set `github.token` in Settings. Only test builds use `FTLL_GH` on a
  satellite. For GitLab, run `glab auth login` on the satellite. `FTLL_GLAB` overrides its path.
  GitLab defaults to gitlab.com. Set `FTLL_GITLAB_HOST` on the satellite for a private host.
  GitLab reads the latest 100 notes and the head pipeline. It supports opening and linking
  merge requests, comments, approvals without a comment, merge or squash at a reviewed SHA,
  labels, closing and reopening. Use GitLab for line discussions, reviewer or assignee edits,
  requests for changes, marking a draft ready and rebase merges. The Construct handles
  [first publication](REPOS.md#24-pushes-and-pull-requests-go-through-the-construct)
  through GitHub. A thread's pull request is `Thread::pr`, changed only by
  `thread.pr_linked`, `thread.pr_updated` and `thread.pr_unlinked`, so the construct's mirror
  and every sidebar carry it. One loop (`keep_prs`) reads linked, open pull requests on a
  schedule with backoff and a rate-limit pause, links ones found on a thread's branch, and
  delivers follow-ups. A watch's news (new failing check runs, new reviews and comments) is
  marked in `git_pr_marks` and queued in `git_pr_wakes` in the transaction that records the
  read; a follow-up is sent with `message.send` once the agent is free, under the request id
  `prwake-<id>-<attempt>`, so a crash after sending replays the receipt instead of sending
  again. Every change to one thread's pull request runs under that thread's lock.
- **Status is pushed.** A thread subscription also carries its workspace's `GitStatus`. One
  watcher per folder, shared by every subscriber: `notify` on the repository's git folders (HEAD,
  index, refs, packed refs; object and log writes ignored), a turn ending in it, `git.refresh` (the
  app regaining focus), and a 30 s tick; bursts within 150 ms are read once, and only a status that
  changed is sent.
- **Checkpoints** (`checkpoint`): a tree of the workspace when a thread is made and as each turn
  ends, captured from a temporary copy of the index with `add --all` and `write-tree` (untracked
  files in, ignored ones out, the real index untouched), kept by `refs/ftll/checkpoints/<thread>/<seq>`
  and recorded in `git_checkpoints` (satellite migration 4). A turn's diff is the checkpoint before
  it against its own, or against the workspace now while it runs.
- **Pull and restore** (`pull`, `restore`): `git.pull` fast-forwards only, under the repository's
  lock; `git.auto_pull` keeps a default branch up to date when nothing of the user's is in the way.
  A restore puts a thread's files back as its checkpoint before a turn had them, if they are still
  as the plan the user confirmed saw them; the versions it replaces are saved under
  `refs/ftll/restores/<thread>/<n>` and recorded (`git_restores`) first, so Undo restore puts them
  back and a crash mid-restore is finished by the same request. For a selection, a temporary
  index builds a tree with just those files replaced. Undo uses the difference between the saved
  and applied trees so it leaves later edits to other files alone.
- **Diffs**: a turn, uncommitted changes (HEAD against the workspace, untracked files included),
  the branch against where it left its base (`origin`'s default branch, else `main` or `master`),
  or one commit against its first parent; renames found, binary files marked. A diff over 1 MB
  goes as a blob on a lane (`blob.get`), so it never holds up chat on the link; diff blobs are
  capped at the newest 16. Over 64 MB is refused. The commit list is the branch's own commits since
  its base (the newest on HEAD when it has none), at most 100.

### Terminals

`native/crates/ftll-satellite/src/terminal` runs one PTY per terminal with `portable-pty`, which starts
the user's login shell (`$SHELL -l`, `TERM=xterm-256color`, `COLORTERM=truecolor`) in a session of
its own in the thread's workspace (checked as git's is: symlinks resolved, refused if one was
swapped in). It keeps every `unsafe` call (`openpty`, `setsid`) in its own crate, which this
workspace forbids, and does ConPTY on Windows. Its reads and writes block, so each terminal has
OS threads of its own (read, write from a bounded queue, wait), never a Tokio worker.

- **Terminals belong to the satellite**, keyed by thread and an id the app picks (`term-1`), so
  two opens of one id start one terminal. At most 16 per thread and 64 per machine. They keep
  running with no app attached and stop on `terminal_close`, when their thread is deleted (also
  one that was starting then), or when the satellite stops. Stopping hangs up the session:
  SIGHUP and SIGCONT to the shell's group and the foreground group, the PTY closed, then after 2 s
  SIGKILL to both groups and to every process left in the shell's session.
- **History** (`history`): the newest 5,000 lines or 8 MiB, whichever is less, cut after a
  newline where it can. Every byte has an offset from the terminal's start. What is cut still
  passes through a VT parser, which remembers the modes it set (alternate screen, bracketed
  paste, application keys, mouse reporting), so a replay from the cut starts with a preamble that
  sets them again; a full-screen program is sent SIGWINCH so it redraws.
- **An attach is a lane** (`serve`). `terminal_attach` answers with a lane ticket and the offset
  output starts at: where the app's `after` left off, or a reset and the whole history when that
  offset is gone. Output frames go at the lane's pace straight from the history, so nothing buffers
  beyond it: an app that falls behind the history gets a reset and the history again. Input bytes
  come back on the same lane. A terminal running `yes` keeps chat delta p99 under 1 ms on the same
  link, flowing or stalled (`ftll-testkit/tests/it/link_latency.rs`).
- **Through the construct** (`ftll-commander/src/server/terminals.rs`), a terminal request goes
  to the machine whose log holds the thread, under the app's request id. For an attach the
  construct accepts the satellite's lane, opens one of its own to the app and copies chunks
  across one at a time each way, so credit paces end to end. Watching (`terminal_list`, an
  attach without `open`) needs `read`; starting, resizing, closing and typing need `operate`, and
  a read-only device's keystrokes stop at the construct.
- **The app's side** (`ftll-client/src/terminal.rs`): one driver task per attached terminal,
  living across reconnects; on every link it attaches again from the offset it has read up to.
  Output goes to the app through a bounded channel, so an app that reads slowly slows only its
  lane. Up to 64 KB typed while no link is up waits for the next one.

### Files

`native/crates/ftll-satellite/src/files` serves the Files panel, Go to file and Search in files. A
request names a scope, never a path to the folder: the satellite resolves the thread's worktree
(or its project's folder) through symlinks and refuses one that no longer resolves to itself.

- **Confinement** (`fsops`). Every path is opened from the folder as a `cap-std` capability,
  component by component: `..` past the folder, absolute paths, and symlinks leading outside it
  (or to an absolute target) are refused, and what is read is checked on the open handle, so a
  file swapped in between a check and the open is never read. `.git` is git's. All of it runs on
  the blocking pool.
- **Saves** are optimistic: `files.write` carries the hash the file was read with, and under a
  per-file lock the satellite reads the file again and refuses (`Conflict`) if it changed. The
  new bytes go to a temporary file beside it, renamed over it (in place through a symlink). A save
  is idempotent by request id like every command.
- **The index** (`index`): one per folder (at most 8, idle ones dropped), walked once with git's
  ignore rules (`ignore`, hidden files kept, `.git` and symlinks out), bounded by 200,000 paths and
  20 s. A watcher (FSEvents, inotify) keeps it current: a burst settles for 100 ms, then each
  touched folder is listed one level deep and new folders walked. A loss event rebuilds the
  named subtree. An unscoped loss or more than 512 touched folders starts a full background walk.
  FSEvents can miss changes without reporting a loss. On macOS each search checks the root and
  up to 31 more directory timestamps in rotation, listing only changed folders. Idle indexes
  never poll. Opening the Files panel reads the directory directly.
  `files.find` scores the snapshot with nucleo's matcher behind a per-path character mask, on up
  to 8 threads: 0.45 ms p50 and 1.3 ms p95 per keystroke over 100,000 paths, round trip.
- **Content search** (`grep`): the index's files, each at most 1 MB and not binary, searched with
  `regex` (literal unless asked, smart case) on 4 threads; matches stream in batches every 50 ms;
  the search ends after 2,000 matches or 10 s and stops as soon as its subscription goes. Through
  a construct (`server/files.rs`) the subscription is relayed from the machine, and unsubscribing
  there unsubscribes on the machine.
- **Open in** (`editors`): the installed editors (app bundles on macOS, commands on `PATH`
  elsewhere), and opening a file at a line with each editor's own convention.

### Managed permission modes

An administrator can install a system policy file on each satellite. On macOS the path is
`/Library/Application Support/FTLL/policy.json`, on Linux `/etc/ftll/policy.json` and on Windows
`C:\Program Files\FTLL\policy.json`. Keep the file and directory writable only by administrators.
Restart the satellite after changing it.

```json
{"schemaVersion":1,"limits":{"maxRuntimeMode":"auto-accept-edits"}}
```

The modes in order are `approval-required`, `auto-accept-edits`, `auto` and `full-access`. An
absent file leaves them all available. An invalid or unreadable file prevents startup. A lower
cap reduces a higher saved default. A thread already above the cap keeps its setting and cannot
run or fork until the user lowers it. Moves to a satellite with a stricter cap require the
same change before import. The cap applies to modes only. Existing grants still apply in
permitted modes.

## Backends

A backend reports events about its own sessions (`BackendEvent`): an item upserted by a stable key,
a text delta for a key, a run it started itself, a run's end, a rename. The daemon maps sessions to
threads and keys to turn items.

`ftll-opencode` needs OpenCode 2.4.6 exactly (`OPENCODE_VERSION`; another version is refused at
connect). It reads the `/api/event` stream (`pump`) and hands each event to its session's task
(`session`). One task per session owns everything about it: the busy period going and the run it
is, our prompt on its way, the read-back it owes, its interrupt barrier, the newest stored message
it has accounted for (in memory only; a new task starts from a read), the mapper's item state, held
text deltas (joined every 33 ms) and live events held during a read-back. Every input arrives on
that task's one bounded channel, in order. Every request it makes is checked against its state
before it goes out, and its answer is checked against the server it was for. A task holds what it
shares weakly, ends when the daemon stops listening, and is evicted when idle and unheld. It is
never evicted while anything is outstanding: a period going, a prompt, an ask it showed and nobody
answered, or an obligation a unit holds for it (`Shared::oblige`, `OpenCode::oblige`: an unfinished
child, a watched request, an open card, a read on its way), so later events find what it knows.

- **A run is one busy period** of the OpenCode session, from `session.execution.started` to its one
  terminal event. OpenCode folds everything that happens while the session is busy into that
  period (the prompt that woke it, prompts steered in, its own wake-ups), so everything live
  between the two belongs to it. Lifecycle events carry no ids; the period is the unit.
- **Our prompt names its period.** A Send goes out under a message id FTLL chooses, which OpenCode
  keeps as the inbox id and the user message id; `session.inbox.delivered` with that id says which
  period took it, and that period is the user's run. Nothing else does. A period that opens while
  our prompt is on its way is held undecided until then; one that ends without taking it is
  OpenCode's own run (`RunStarted`), and the prompt waits for the period that takes it. FTLL
  refuses a Send while it shows a period open (`BackendError::Busy`), since OpenCode would steer it
  into that period. Answers to sending (and withdrawing) a prompt are matched to it by its id.
- **Asks.** A tool's ask names the message of the step that made it and belongs to that step's
  period. An ask in an undecided period makes the period OpenCode's own run at once, so it can be
  answered; the user's run waits beside it, and if that period takes the prompt after all, the
  user's run joins it and ends as it does. An ask made on its own (`POST
  /session/{id}/permission`, naming no message) is a card in no run, since OpenCode doesn't end it
  with a period; so is an ask FTLL can't place, or one held while a read-back ran, once a read finds
  it pending. Read-backs read pending asks whether or not the session is busy, and close the card of
  a shown ask no longer pending (answered in a gap).
- **Stop** interrupts the current period (OpenCode's interrupt is session-wide). A prompt not yet
  taken is withdrawn instead (`DELETE /api/session/{id}/inbox/{inboxID}`, confirmed by
  `session.inbox.cancelled`). A withdrawal with no answer is followed by a read and another try,
  never by an interrupt, which would resume the prompt. No prompt goes out while an interrupt is
  unanswered or until the session is seen idle after one that stopped something. FTLL never stops
  waiting for an interrupt's answer; one lost while its server lived may still land on the next
  period, so prompts wait until that server is gone.
- **Gaps are read back.** A dropped stream or a dead server owes a snapshot: the session's
  durable sequence number, whether it is busy, its messages back to the newest idle marker FTLL has
  accounted for, pending asks, pending prompts and its title, then the sequence number again. Equal
  numbers make it one point in the event order; otherwise it is read again, a few times, then
  retried later with backoff. Stored messages are cut into periods at their idle markers. A
  session active with nothing after its last idle marker is settling the period that marker
  closed (OpenCode counts it active until cleanup is done, which writes nothing), not running a
  new one. A prompt admitted while a read ran is read again from after it. Periods
  that ended in the gap are reported whole, one still going is read whole and continues live, and
  work after the last idle marker with nothing running died with its server. Live events are held
  during the read and replayed after it; durable ones the snapshot covers (by `durable.seq`) are
  dropped. A title changed in the gap comes back from the snapshot.
- **Server death** fails the period going (plain `serve` doesn't resume it), once the next server's
  read-back confirms it stopped; a Stop for it sends no interrupt to the next server. A prompt
  whose answer never came (its server died, or the request failed) is answered
  `BackendError::InDoubt`, and a read-back decides: stored, it ran; pending, it waits (and with
  nothing running, it is sent again under its id, which wakes the session: plain `serve` keeps the
  inbox but wakes nothing for it); neither, the run fails with the error. A prompt whose run ended
  before OpenCode said it never ran is withdrawn when a read finds it pending. The daemon leaves
  runs ended by `Cancelled` or `InDoubt` to the backend's own end event.

Stock `opencode serve` keeps no event log (its bus doesn't persist), so
`/api/experimental/session/{id}/log` reports only the current sequence number (`log.synced`). FTLL
uses that number to bracket its snapshots. Exact replay from the log needs a server that persists
events; until then, read-backs are the recovery.

- A subagent works in a child session, reported under its root. One routing task in `Shared` owns
  the routes (`routes`) and changes them only in stream order. A child's events, and a shell's (by the session
  that started it), go to the root's task. There the mapper keys them inside the child's namespace
  and points them at the subagent's card.
- Which child a call used comes only from its tool part's `metadata.sessionID`, never from a title
  or prompt text.
- While a session's ancestry is unknown (its `session.created` was lost), the pump holds its events
  and asks OpenCode for its parent, then each unknown ancestor's in turn. At most 8 lookup requests
  are out at once. A failed one waits on its own timer while others take its slot, starting at
  250 ms and doubling to 30 s; with the request's own deadline of up to 30 s, tries of an
  unreachable server start about 30 to 60 s apart. A lookup no longer needed (its session was
  claimed, or its ancestry became known) is dropped at once, and an answer to an attempt that
  isn't current is ignored. A root's task that finds the card a child works for claims it. A
  parent that is known, claimed or from OpenCode's events, is never undone by a lookup's answer.
  Once the chain reaches a root, everything held goes on in stream order. A session OpenCode says
  is gone belongs to no thread, so what it held is dropped, counted in the log.
- In the root's task, a child's work waits until a card claims it. If none does within 5 s, or its
  session is deleted first, the work goes under a stand-in "Unclaimed subagent" card. If a real card
  claims it later, each of its items moves there under its own key: it is reported again with its
  current body (streamed text and shell output included) and the real card as parent. Nothing is
  replayed. An item a run's end or the server's exit closed moves with the status it really
  closed with.
- One budget (`held`) covers everything held and kept, the pump's and every root's, held events
  and stand-in bodies alike: 32 MB in all, 2,000 events or 8 MB per session, and 4 MB per event.
  Past it, the largest consumer across both kinds loses its oldest first. Every loss is counted
  and said in the transcript, and at most 4,096 keys are tracked.
- Subagent work belongs to the parent session's current period, but a child's own period can
  outlast it: the parent's run ending doesn't close the child's items or its card (the daemon
  leaves items with a parent, and subagent cards, to the backend), the child's own end does. A
  child whose end the root hasn't seen when its period ends is read back then. The root's task
  holds an obligation (`Shared::oblige`) while a child of it runs, has a card open, or asks, so
  it isn't evicted when idle.
- A card stands for one call, and follows its prompt through the child's inbox: the call's
  progress names the child, its prompt is admitted (`session.inbox.enqueued`) and taken
  (`session.inbox.delivered`) by the period going or the one it starts. That period's end closes
  the card with its outcome and last reply; the child's report to its parent, delivered after the
  end, gives the result of its oldest ended period not yet reported, never of a call still
  working. A card closes with its parent's run only if its call never named a child, its prompt
  never went out, or it went to an idle child nothing will start. Where a gap or a held read hid a
  prompt's place, a read of the child decides: running, the card is the period's; idle with
  prompts waiting, the next period's; idle with none, over. A card known only from a read-back
  whose call's time the parent's stored message gives took the child's period going then, or
  the first to begin after it; a prompt's own id, once seen, names its period exactly. A child counted active with nothing after its last idle marker is settling, not
  running. A read only settles cards that haven't
  moved since it was asked. Work already shown under a call's card stays there: only a stand-in's
  or a recovery card's work moves. Once a child's prompt is taken, its next work shows under that
  call's card.
- A read-back applies the root's run on its own, then reads back what each child session the run's
  cards name did since the run's prompt, and anything since the child's last message seen live (a
  gap may have hidden a whole earlier period of a reused child). Of what came before, only items
  still shown open come back, so an end a gap hid closes them. Each child is read separately, with
  its own retries, and the thread says "Recovering subagent work…" until every read lands. A
  child's read is bracketed like the root's: its sequence number before and after, whether it runs
  asked before its messages. Its live events wait while it is read; afterwards, any at or below the
  sequence number the read stands at are already shown and are dropped, so a stale event can't
  move work to a later call's card. A read that live work, a new card, a gap or a new server
  overtook is never applied; a live call naming the child joins it, and it is asked again. A child
  read while it ran is read again once it ends. OpenCode records nothing that links a child's prompt to the call that sent it, so a
  read-back never splits a child between calls. A child one call named goes under that call's
  card. A child more than one call named, or whose calls can't be counted, goes under one card,
  "Recovered work from a subagent used more than once". Live work stays per call, exact from the
  stream, and an item already shown under a call's card stays there when read back. A late stream
  update keeps a recovered item's shared card. Only a history read that identifies a single call
  can move it off that card. A history too long to read back to the run's start, a child that is gone, and a child
  that can't be read after 8 tries each say so on the card. At most 64 children are read back per
  read-back, and the transcript says how many were left out.
- A running shell's output reaches the stream only when it ends, so the task reads it while it runs.
  Each reader belongs to its busy period and its server. It stops when the shell exits, when its run ends
  or is dropped for any reason, or when the server is replaced. Across a dropped stream it carries
  on from its cursor.

Known costs and limits of the transcript's backend side, to revisit:

- A child's admitted prompt carries no call id. When two calls name the same child before either
  prompt arrives, FTLL reads the child's stored prompts to match them to calls. Identical prompts
  can still be ambiguous. Recovered work then shares the child's recovery card.
- A call whose events a server's exit took, whose child's period died with that server and ran
  again since, can't be told apart from the later period: its card shows how the child's latest
  period ended.
- After the satellite restarts, no backend session reports what was open, so it all closes as
  interrupted, subagent cards and their work included. A period of the old daemon's run that the
  new one reads from the checkpoint shows as a run of OpenCode's own after it, ended as the period
  did: the new daemon can't know the old run.

- A shell's exit names only the shell, so the pump hands it to every session task, and each checks
  whether the shell is its own. Enqueuing costs about 0.2 ms for 100 tasks and about 1.9 ms for
  4,096 (debug, before the tasks run). If session counts or exit rates grow, keep a bounded index
  of shell to owning session instead.
- A shell started after its root's run ended (a background subagent's, say) isn't read live:
  readers belong to the root's live run. Its output arrives with the tool's result.

Permission requests and questions (`requests`, Approvals) belong to the thread's session task,
with the rest of a subagent's work: the routing above sends a subagent's events to its root's task,
where the requests module takes its asks, questions and answers, and its comings and goings.
These requests take the place of the asks described above. A request the period's own work asked
(a tool's, about a message the period wrote or took) shows in that period's run; a subagent's shows
with the subagent's other work, under its card; any other (made on its own) is a card of its own,
in no run, and the task reads that one request to check it still waits (the stream can bring an
ask after a read-back found it gone). A tool's ask about a message the period going didn't write
shows only once OpenCode says it still waits. Each request also notes the work it was asked in,
which decides when it ends: a tool's request is asked in the work running the tool (the thread
session's period, or the subagent's work), and OpenCode drops it when that work ends, so FTLL ends
it then. Any other (`Permission.ask`) waits until answered: when work in its session ends, FTLL
reads that request rather than expire it. When the server dies, every request still open expires.

A request closed here stays closed: a live ask that arrives after it (the stream catching up) opens
nothing, and only a read-back can open it again. A card ends once, as it first ended. When the
stream comes back, the task reads back what still waits under its session tree and which subagents
still work. Requests settled live meanwhile aren't reopened, subagents started or ended meanwhile
keep what the stream said, and a read-back overtaken by too many settlements is redone. A task with
a request waiting or a subagent working isn't let go when idle; once idle that long, it reads back
instead, in case the news that they ended was missed.

A Stop that reaches the period or prompt it names (or, with neither open, finds a subagent still
working) also stops the thread's subagent sessions, 16 at once, retrying those that fail, and says
how many are left if any are. The session task owns that work: no prompt goes out until it is done,
and it stops only subagents that started by the period the Stop was for, so a Stop never reaches
work started after it. A Stop for a period already over stops no subagent.

`opencode serve` runs with its own data and config folders, so nothing of the user's own OpenCode
changes what asks, and reads each project's own config as OpenCode does. Every session carries
`* ask` followed by a deny for each tool that would act without asking; as the session's own rules
they stand above any project's or agent's. A project's config can still run code outside them
(plugins, MCP servers, formatter commands), so a project with any OpenCode config of its own waits
for the user's choice, as an editor asks before trusting a folder: trust it, and its config runs
outside FTLL's guarantee, or run it without its config on a second `opencode serve` (started when
first needed, its session ids marked `restricted:`) where `instructions` gives agents the project's
`AGENTS.md` and `CLAUDE.md` itself, as session instruction entries attached before each prompt goes
out. FTLL runs only the OpenCode version it audited, checked on every start.
[opencode-tools.md](opencode-tools.md) has the audit, and a live test checks it against what the
server offers the model.

Reads have a deadline (connect 5 s, request 30 s, opening the stream 10 s including an error body,
server start 30 s in all). Requests whose effect can land after FTLL stops waiting (a prompt, an
interrupt, a withdrawal) have none past connecting: they answer, or their connection or server
dies. It is tested against a captured real stream (`tests/fixtures`), a
scripted server (`tests/it/stream.rs`), a stand-in server process (`tests/it/supervise.rs`), and the
simulation below. The OpenAPI spec of the pinned OpenCode version is in
`native/crates/ftll-opencode/openapi/`.

## Simulation

`native/crates/ftll-satellite/tests/it/simulation` is the merge gate for the session and run lifecycle. A seeded,
in-process OpenCode 2.4.6 (`world`, modelled on its source) drives the real orchestrator (with its
store inline, `Orchestrator::new_inline`) and the OpenCode backend's session tasks
(`OpenCode::with_api`) on a single-threaded runtime with a paused clock, so a seed is one exact
history. The world has busy periods made of model steps, each with its own message, that write
text, run tools and ask permission; a durable inbox whose prompts and notices are taken only where
a step begins, with idempotent admission by id that wakes the session; a settling window after each
terminal event; failed steps, and rejections that end a period; session-wide interrupts that
resume pending prompts; asks made on their own; work it starts itself; durable sequence numbers
and ephemeral events; idle markers; retitles; publish lag; request delays both ways; reads that
answer after FTLL's deadline; stream drops; and server restarts that resume nothing but keep the
inbox. Subagent calls run in steps of their own (input, progress naming a new or existing child,
admitting the prompt, starting the child unless it runs, returning), up to two interleaved per
period, joining a running child's period or starting the next; the child has its own sequence
numbers and reports to its parent after each end, which wakes the parent. Tools run as shells
whose output grows while they run. A random history is 150 actions: sends, Stops (current and
stale), replays of earlier requests, approval answers, the daemon applying queued backend events
at its own pace, and server-side progress and faults.

After every action the daemon's new log is checked (a run ends at most once, no item loses what it
had or moves to another run, and a thread the user titled stays theirs, showing their newest
title). After everything settles, the outcome is checked against what the
server did, period by period: each accepted prompt's run ends once; a period that took a prompt is
that prompt's run, and its reply, tools and asks land there (one that asked before taking it is
shown as OpenCode's run, and the prompt's run joins it); a period of OpenCode's own is one run, and
no two periods share one; every run ends as its period did (completed, interrupted, failed, or
failed with its server), and a run ends interrupted only if its period was interrupted or its
prompt was withdrawn; finished tools keep their result however their period ended; an ask shows
once, with the answer given; an ask made on its own and still pending is shown; nothing FTLL sent
is left in an inbox; titles
agree (a thread whose title is OpenCode's shows OpenCode's; OpenCode comes to show a title the user
gave, written back, also when it retitled the session in a gap; the writes then stop, at most a
dozen per user rename, OpenCode retitle or restart); replays answer as the original; idle tasks are evicted. Approvals adds to the world steps that start a subagent, which works in a session of its own, in
the background, asks for its own tools, and may outlive its period; asks for commands or reads,
some offering "always"; and runtime mode changes. The simulated server gets "once" for an "always
allow", as FTLL's client sends it; a reject fails the tool with FTLL's feedback (the model goes on)
and rejects the asks waiting from the same message, as OpenCode does. Its checks: every ask is
either answered under the mode and grants it arrived under or shown as a card, never both and never
neither; a card is answered only by the user or by a grant the user made that covers it, checked
on its own rather than read from the card, so a mode change never lets a waiting ask run unasked;
every card ends once and keeps its decision; no card still waits once its request is gone (its
period, subagent or server); a subagent's ask is in no run.

For subagents and shells: each call has one card (none only if a stop cut the call short and a gap
took its events); a card never closes while the child period that took its prompt runs, or while
a running child holds its prompt; once everything settles it is closed, with an end time,
completed with the child's reply if that period completed, failed if it was stopped or died with
its server; work shown under a call's card never moves to another call's; a child's completed
period has its reply and finished tools, none lost (the simulated server never deletes a child, so
no 404 excuses a loss), each under the card of a call it served (or that named the child while it
ran) or that child's own shared "used more than once" card, and nothing is left under a stand-in; no
shell reader is still reading once every period has ended, or 10 s after its server was replaced;
the held bytes stay within their budget after every action. Settling waits until no request to the
server is out and no child's report waits, so a slow read-back can't land after the checks.
`FTLL_SIM_KEYS` adds backend keys and parents to a replayed seed's trace.

`cargo test -p ftll-satellite --test it simulation::` runs seeds 0 to 1,999 (about 30 s with 18 threads) plus the scripted
regressions in `scenarios.rs`, one per bug found. The eighth review's probes of the session task
are kept as tests too: `native/crates/ftll-opencode/tests/it/probes.rs`, the timed-out interrupt in
`tests/it/stream.rs`, and `native/crates/ftll-satellite/tests/it/sparse_bodies.rs`. `cargo test --release -p ftll-satellite
--test it simulation:: -- --ignored` runs 50,000 seeds (about 12 minutes in release with 18 threads). `FTLL_SIM_SEEDS`,
`FTLL_SIM_FIRST` and `FTLL_SIM_SEED` widen it or replay one seed with its full history;
`FTLL_SIM_THREADS` sets how many seeds run at once (a third of the cores by default). Add a
scenario for every bug it finds.

## Test kit

`native/crates/ftll-testkit` (dev-only) holds what tests across crates share: `Scripted`, a deterministic
agent backend; `Daemon`, a satellite on it in the test's own process; `Client`, a line-protocol
client; and `Fleet`, satellites as child `ftll` processes, each with its own data folder, `--name`
and port 0, for anything about processes, links and restarts. Units C2 and C4 grow `Fleet` into a
construct and N satellites. The tests that run the `ftll` binary itself live in `native/apps/cli/tests`.

## Client

`ftll-client` runs one connection per machine on a background thread. It reconnects with backoff,
resubscribes the shell and every watched thread from their cursors, and resends unanswered commands
with their original ids. Connecting and the handshake have a deadline, and dropping the last handle
ends the thread even mid-handshake. A welcome from another log clears everything the store held. It reports `Update`s through a callback; the Rune app forwards each with
`AppHandle::update`, so state changes land on the UI thread and several updates in a frame commit
once. `Store` is the pure fold the UI reads.

The desktop app connects to `127.0.0.1:7420` (`FTLL_PORT`). When nothing answers, it starts
`ftll up` from the `ftll` beside its own executable (else on `PATH`), detached in its own process
group. It outlives the window: it belongs to the machine, and the next launch reuses it.

## UI

`ftll-ui` is one folder per area: `app` (shell layout, state, every user action), `sidebar`,
`thread` (header and transcript), `composer`, `git` (the right panel's Diff tab, the workspace and
branch controls), `theme`, `widgets` (menu, toast and confirm overlays any area can use), and
`scenes` for headless snapshots. Scenes build state by folding the same updates a daemon sends.
The composer's settings (Return or Cmd/Ctrl+Return, queue or steer by default, the model for new
threads, stashed prompts) and the bytes of files the user attaches come from `ftll_client::device`,
a worker thread on the app's own machine, so the UI never reads a file itself.

The right panel (`git/panel`) is a thin column on `ftll-design`'s `side_pane` and `pane_head` with
Diff, Terminal, Files and (once the agent made one) Plan tabs. The Diff tab draws rune-kit's
`DiffView`, a virtual list of file headers, gaps and lines, unified or split, with find marks: a
frame builds only what is on screen. Every diff request is bound to the thread and a generation
bumped by any change of what is shown; late answers are dropped. A status change, a file edit
finishing or a turn ending reloads a live diff (uncommitted, branch, the running turn), one request
at a time. The workspace and branch controls sit in the thread's bar until the composer has a
toolbar row.

The transcript (`thread/`) never does per-frame or per-delta work in proportion to the thread. A
row model (`timeline`) is rebuilt only when an item appears or changes status, a run starts or ends,
or a fold or subagent card opens; a streamed delta bumps the revision of its item and of every card
it sits in. Everything that can be long is rows of its own: each tool call (a long run folds behind
one fold row) and each step of an open subagent card, so `virtual_rows` builds only what is near the
viewport, each row memoised on its revision (composer state is never an input). The viewport keeps
the reader's row in place while content above it grows. Images decode only when their row is drawn,
at thumbnail size, within a byte budget. What the transcript can't do itself (open a file, show a
diff pane) it raises as an `Intent`, with a path confined to the project, for the pane that handles
it.

The Terminal tab (`terminal/`, mounted in `panel::shell` as `panel::Tab::Terminal`) draws
terminals natively. Its actions (split beside, split below, new, and the selection to the chat)
are icon buttons in the panel head; once a thread has two terminals they show as tabs made of the
panel's own `parts::panel_tab`. `alacritty_terminal` is the emulator
(its grid, scrollback, reflow, modes, selection and per-line damage; its PTY goes unused), fed
on a thread of its own per terminal in 16 KB slices under its lock, so a frame never waits on
more than one slice and never parses. Each frame copies only the rows the emulator marks damaged
into a snapshot, and the view draws exactly the viewport: a row is one text element with a span
per style run (JetBrains Mono's glyphs are all one cell, 0.6 em), memoised on the row's hash, with
fills for backgrounds and runs placed by column for rows with wide characters. Nothing per frame
grows with the scrollback, nothing blinks, and an idle terminal asks for no frame. Colours are the
program's, resolved against `ftll-design`'s terminal palette (16 ANSI colours per appearance,
the 256-colour cube, truecolor), and its elements carry the `terminal` trace the rendered lint
reads as program output. Keys follow T3 Code's (`terminal/mod.rs` lists them). A 50,000-line
`cat` and full-screen redraws stay under 2 ms per whole-app frame at p99 in release
(`terminal::tests::frame_budget`).

The Files tab (`files/`) shows the thread's checkout as a tree whose folders load when opened, a
search field whose results stream in (a new query stops the old search on the machine), and a
viewer. Code draws as chunks of 128 lines in one virtual list inside a viewport that scrolls both
ways; the colours come from Rune's own lexers (`rune-highlights`, as the diff and Markdown use)
run over the whole file on a thread of its own, bound to the file's generation. Markdown renders,
images decode off the UI thread, binary and large files say so. Go to file (⌘P) asks the
machine's index on every keystroke and shows only the answer to the query as typed now. The
panel's last tab and dragged width are kept in the window's file.

## Where a feature goes

| The feature... | Put it in |
| --- | --- |
| needs no agent and acts on one machine (worktrees, PRs, terminals) | `ftll-satellite` |
| is fleet-wide state (machines, projects across machines, hub, captains, config) | `ftll-commander` (see [COMMANDER.md](COMMANDER.md)) |
| should be callable by the agent | FTLL's MCP server (`ftll-mcp`, hosted by the satellite) |
| exists in only one harness | that backend crate, behind a `Capabilities` flag |
| is purely visual | `ftll-ui` |

## Accounts

Accounts (API keys, subscription logins, OpenAI-compatible endpoints) live in the construct's vault
and reach every machine in their scope ([BYOK.md](BYOK.md)): `ftll-commander/src/credentials/`
keeps and pushes them, `ftll-satellite/src/credentials.rs` keeps each machine's OpenCode store in
step through OpenCode's credential API (`ftll-opencode/src/credentials.rs`), and
`ftll-ui/src/settings/accounts*.rs` is the Accounts page. OpenCode holds several credentials per
provider with one active; the vault says which, everywhere or per machine, and only the user changes
it. Automatic rotation across accounts is not built and stays opt-in if it ever is.

## Connecting machines

The plan is in [COMMANDER.md](COMMANDER.md) section 2: the app talks only to the construct;
satellites dial out to it over a memory link (`ftll up`), iroh (QUIC by key, the default), TCP with
TLS (loopback and the LAN) or SSH stdio (`ssh host ftll satellite --stdio`). Today the app and `ftll up`
run on one machine over loopback.

No hosted services and no cloud: everything runs on the user's machines. The one exception is a
choice: iroh needs a relay to start connections and to fall back on, and the construct runs its
own. Only when no machine outside its network can reach it does `--relay auto` use n0's free public
relays and DNS (user, 2026-12-09: "yeah go with auto as default"); `--relay commander` never does.

## Rune

Rune is pre-release and git-only. The rev is pinned once in `Cargo.toml` and must match every
`[patch.crates-io]` entry. Bump it on purpose, in its own commit, with the toolchain in
`rust-toolchain.toml` when Rune's changes.
