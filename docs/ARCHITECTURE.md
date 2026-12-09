# Architecture

## Layers

```text
apps/desktop, apps/web, apps/mobile      Rune hosts. No logic of their own.
        │
crates/ftll-ui                           State, views, scenes. Reaches machines only through ftll-client.
        │
crates/ftll-client                       One daemon connection: reconnect, resume, and the state fold.
        │
crates/ftll-protocol                     The contract. Versioned, JSON lines, transport-agnostic.
        │
apps/daemon (ftlld)                      One per machine. Owns everything on that machine.
        │
crates/ftll-backend                      The Backend trait and Capabilities.
        │
crates/ftll-opencode, (later) others     Each drives one agent harness.
```

Dependencies point down only. Hosts depend on `ftll-ui` and pick a connection from `ftll-client`;
`ftll-ui` never depends on the daemon or a backend; backends never depend on each other.

## Rules that keep multi-machine cheap

1. **The UI never touches the machine.** No `std::fs`, git or process calls in `ftll-ui` or the hosts.
   Everything goes through `ftlld`, including on the local machine. `ftll-client` is the one place
   an app reaches a machine: it connects, and starts the local `ftlld` when none answers.
2. **The protocol assumes a network.** Every connection starts with a version handshake. Events carry a
   `Seq` from the daemon's log, and clients resume from the last one they saw.
3. **A daemon is an environment.** Projects, threads and accounts belong to one machine. The UI merges
   many daemons into one view.
4. **Bulk data gets its own stream.** Terminals and large diffs must not hold up chat events.

## Protocol

`ftll-protocol` is one module per subject, so new work adds to its own file:

| Module | Holds |
| --- | --- |
| `rpc` | Framing: `Hello`/`Welcome`, `Request { id, request }`, one `Reply` or `Error` per id, `Stream` items per subscription |
| `ids` | `Seq`, `LogId` and one id type per entity |
| `model` | `Project`, `Thread`, `Run`, `TurnItem` and its `TurnItemBody` union (after T3 Code's `OrchestrationV2TurnItem`) |
| `command` | Client → daemon commands (`project.add`, `project.list`, `thread.create`, `message.send`, `run.interrupt`, `approval.respond`) and their `Reply`s |
| `event` | Domain events as stored in the log, and which stream carries each |
| `shell` | The sidebar stream's snapshot: every project and thread |
| `thread` | One thread's snapshot: its runs and items |
| `sidebar` | Where threads and projects sit (shelf, rank, unread; pinned, archived, scratch), the rules both sides apply to them, and search hits |

A request id is chosen by the client and unique across reconnects. The daemon runs each command's
request id once and stores its outcome, error or reply, so a command resent after a reconnect, even
while the first attempt is still running, gets the first outcome instead of doing the work twice.
`run.interrupt` names the run it stops, so a replay can't stop a later one (protocol 3). `message.send` replies
once the run is durably recorded; a backend failure after that shows as a failed run with an error
item.

A subscription (`subscribe_shell`, `subscribe_thread`) answers with a snapshot, or with only the
events after `after` when that cursor belongs to this log. `Welcome.log` names the log; a client
whose cursors came from another log (wiped data, another machine) drops them.

## Daemon

`apps/daemon` (`ftlld`), by subject:

| Module | Owns |
| --- | --- |
| `server` | TCP on loopback, the handshake, requests, and subscriptions that replay from a cursor then follow live events |
| `store` | SQLite (`~/.ftll/ftlld.sqlite`, or `FTLL_DATA_DIR`): the event log, projections of projects, threads, runs and items, streamed text (`item_text`, one row per append), backend sessions, command outcomes, and schema migrations |
| `orchestrator` | Commands and backend events in, events out. The only writer; appends and publishes under one lock, on Tokio's blocking pool, so subscribers see log order and async workers never wait on SQLite. Backend events are applied in batches |
| `projects`, `threads` | Domain rules: folder resolution, ids, how a run's open items close |
| `backends` | Starting the agent backends (`opencode serve`) |
| `manage` | Thread and project management: rename and titles, shelves, order, unread, delete, fork, search, scratch folders, and a timer that wakes snoozed threads and settles idle ones |

- **Event log**: every change is an event appended with a `Seq`, and the projections it changes are
  written in the same transaction. Snapshots come from the projections; replays come from the log.
  The UI's state is a fold over the same events (`ftll_client::Store`), which gives reconnect,
  scrollback and multi-window sync.
- **Search**: FTS5 indexes of thread titles and finished messages, kept as projections in the
  same transaction as the events that change them. A message is indexed once, when it stops
  streaming, so text deltas never touch it. A search scores titles plus the newest 1000 matching
  messages, builds snippets only for the hits it returns, and runs on its own read-only
  connection, so it never holds the store lock; a newer search on the same channel stops it.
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
- **Backends**: one `opencode serve` per daemon, started with a password generated per process.
  Each thread keeps its OpenCode session, so a conversation continues across daemon restarts.
- **One daemon per data folder**: `ftlld` holds `ftlld.lock` there while it runs. `opencode serve`
  runs under `ftlld --watchdog`, a mode of the daemon binary: it starts the server as the leader of
  a new process group and, when the daemon's pipe closes (however the daemon ends, SIGKILL
  included) or the server exits, stops the whole group, TERM then KILL, until nothing is left, then
  exits. No shell is involved. `opencode.pid` records the server by pid and start time, and a
  daemon that finds that very process still running stops its group before starting its own. If
  the server exits while the daemon runs, the runs it was executing fail with an error item and a
  new server starts with backoff once the old group is gone.
- **MCP server** (planned): FTLL's agent-facing tools (open a preview, ask the user, start a parallel
  thread), attached to every session. Every backend speaks MCP, so a tool written once works everywhere.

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

Reads have a deadline (connect 5 s, request 30 s, opening the stream 10 s including an error body,
server start 30 s in all). Requests whose effect can land after FTLL stops waiting (a prompt, an
interrupt, a withdrawal) have none past connecting: they answer, or their connection or server
dies. It is tested against a captured real stream (`tests/fixtures`), a
scripted server (`tests/stream.rs`), a stand-in server process (`tests/supervise.rs`), and the
simulation below. The OpenAPI spec of the pinned OpenCode version is in
`crates/ftll-opencode/openapi/`.

## Simulation

`apps/daemon/tests/simulation` is the merge gate for the session and run lifecycle. A seeded,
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
inbox. A random history is 150 actions: sends, Stops (current and stale), replays of earlier
requests, approval answers, the daemon applying queued backend events at its own pace, and
server-side progress and faults.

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
dozen per user rename, OpenCode retitle or restart); replays answer as the original; idle tasks are evicted.

`cargo test -p ftll-daemon --test simulation` runs seeds 0 to 1,999 (about 30 s with 18 threads) plus the scripted
regressions in `scenarios.rs`, one per bug found. The eighth review's probes of the session task
are kept as tests too: `crates/ftll-opencode/tests/probes.rs`, the timed-out interrupt in
`tests/stream.rs`, and `apps/daemon/tests/sparse_bodies.rs`. `cargo test --release -p ftll-daemon --test
simulation -- --ignored` runs 50,000 seeds (about 12 minutes in release with 18 threads). `FTLL_SIM_SEEDS`,
`FTLL_SIM_FIRST` and `FTLL_SIM_SEED` widen it or replay one seed with its full history;
`FTLL_SIM_THREADS` sets how many seeds run at once (a third of the cores by default). Add a
scenario for every bug it finds.

## Client

`ftll-client` runs one connection per daemon on a background thread. It reconnects with backoff,
resubscribes the shell and every watched thread from their cursors, and resends unanswered commands
with their original ids. Connecting and the handshake have a deadline, and dropping the last handle
ends the thread even mid-handshake. A welcome from another log clears everything the store held. It reports `Update`s through a callback; the Rune app forwards each with
`AppHandle::update`, so state changes land on the UI thread and several updates in a frame commit
once. `Store` is the pure fold the UI reads.

The desktop app connects to `127.0.0.1:7420` (`FTLL_PORT`). When nothing answers, it starts the
`ftlld` beside its own executable (else on `PATH`) in its own process group. The daemon outlives the
window: it belongs to the machine, and the next launch reuses it.

## UI

`ftll-ui` is one folder per area: `app` (shell layout, state, every user action), `sidebar`,
`thread` (header and transcript), `composer`, `theme`, `widgets` (menu, toast and confirm overlays
any area can use), and `scenes` for headless snapshots. Scenes
build state by folding the same updates a daemon sends.

## Where a feature goes

| The feature... | Put it in |
| --- | --- |
| needs no agent (worktrees, PRs, usage, costs) | `ftlld` |
| should be callable by the agent | FTLL's MCP server in `ftlld` |
| exists in only one harness | that backend crate, behind a `Capabilities` flag |
| is purely visual | `ftll-ui` |

## Accounts

OpenCode stores several credentials per provider and switches with `credential.activate`. Claude
subscriptions use Claude Code logins: one `CLAUDE_CONFIG_DIR` per account, listed in the
`claude-agent` provider's `configDir`. FTLL lists one folder at a time so switching stays the user's
choice. Automatic rotation across accounts to dodge limits is off by default and opt-in per provider.

## Connecting machines

1. **Loopback**: the app and `ftlld` on one machine.
2. **SSH**: the app starts `ftlld` on a remote host and tunnels to it.
3. **Peer-to-peer** ([iroh](https://github.com/n0-computer/iroh)): dial a daemon by its key, with NAT
   traversal. Pairing by QR code or pasted key.

No extra infrastructure: FTLL runs no hosted services, cloud or relays of its own. Everything runs on
the user's machines.

## Rune

Rune is pre-release and git-only. The rev is pinned once in `Cargo.toml` and must match every
`[patch.crates-io]` entry. Bump it on purpose, in its own commit, with the toolchain in
`rust-toolchain.toml` when Rune's changes.
