# Threads across machines

How a thread goes from "start" to "an agent runs on some machine", what hurts in that path today,
and the shape it should move to. Written by unit A2 on 2026-12-17 against main at `b19c181`.
[ARCHITECTURE.md](ARCHITECTURE.md) and [COMMANDER.md](COMMANDER.md) stay the reference for how
each part works; this doc maps the whole path and plans its cleanup.

Paths are under `native/crates/` and shortened: `cmd/` is `ftll-commander/src/`, `sat/` is
`ftll-satellite/src/`, `oc/` is `ftll-opencode/src/`, `link/` is `ftll-link/src/`. Claims marked
*inferred* come from reading the code, not from a run.

## 1. The path today

```text
client: thread.create / placement.thread_create { on }
  │
  ▼ construct (cmd/)
  server/router.rs:272   thread_create
  repos/mod.rs:285       copy_for_thread: makes sure a machine holds the repo (own placement rule)
  placement.rs:184       Core::place: checkouts, roles, cordon, slots (Auto only), home first
  router.rs:570          forward: link up → send under the client's RequestId
                                  link down + when_online → outbox.rs (per-machine, durable)
  │
  ▼ satellite (sat/), over ftll-link (memory, TLS, iroh, SSH stdio)
  orchestrator.rs:717    start_session on the backend, then record thread + session
  orchestrator/composer.rs  message.send: thread gate → admit (slots, restart gate) → outbox row
  orchestrator/slots.rs  threads.slots: a full machine parks the message (thread_slots table)
  │
  ▼ backend (oc/)
  lib.rs:485             supervise: one `opencode serve` (+ a restricted one), restart with backoff
  pump.rs:21             one SSE reader, reconnect with backoff, 45 s silence = stuck
  session.rs             one task per session: periods, prompts, read-backs after gaps
```

### 1.1 Placement and admission

- **The rule lives in `Core::place_with_layout`** (`cmd/placement.rs:184-283`): machines holding
  the project (home first), refused if not git, `fleet.threads` on and `fleet.cordon` off, slots
  checked only for `Place::Auto` (`:264`), then home, else the least busy online holder, else the
  first holder offline (`:272-280`).
- **Callers that pick a machine for a new thread**: the router (`router.rs:560`), `ftll_thread`
  launch through `captain::place_crew` (`tools/thread.rs:546-587`), hub PM threads
  (`hub/wake.rs:92`), dreams (`hub/dream.rs:621`), captains (`captain/mod.rs:498`) and
  automations (`scheduler/fire.rs:846-889`) all end in `Core::place`. Three of them are the same
  five-line "pinned machine, else Auto" wrapper.
- **Callers with a rule of their own**: swarm batches (`swarm/plan.rs:334-348`: online, roles,
  slots counting the batch's own starts, least busy, no home preference), `copy_for_thread`
  (`repos/mod.rs:285-296`), `captain::place_for` (`captain/mod.rs:463-494`: ignores roles and
  slots) and errands (`chief/errand.rs:53-58`: always home, no roles, cordon or slot check).
- **Satellite admission is two mechanisms.** Thread slots are durable and FIFO
  (`sat/orchestrator/slots.rs:87-131`, table `thread_slots`), checked at five sites in
  `orchestrator/composer.rs` (`:1150`, `:1213`, `:1678`, `:1764`, `:1900`). The loadout restart
  gate is an in-memory `RwLock` (`sat/loadout/mod.rs:62-77`) taken at four composer sites, by
  builds (`build/mod.rs:88`) and by autopilot turns (`git/autopilot/turn.rs:188`), which never
  check slots (*inferred*: autopilot turns bypass `threads.slots`).

### 1.2 The link

- **The satellite dials** with ftll-link's `Reconnect` (`sat/uplink.rs:450`; jittered backoff
  200 ms to 10 s, reset after 10 s up, `link/reconnect.rs:16-46`) and registers with machine, log,
  build, load, backend health, labels and fleet (`sat/uplink.rs:97-114`). Every 10 s it sends load
  and backend health (`:141-156`).
- **Refusals**: `Version`, `Role`, `Auth`, `Pending` (`ftll-protocol/src/link.rs:136-145`); only
  `Pending` retries. A newer construct's `Version` refusal makes the satellite take its release
  (`sat/uplink.rs:457-477`); `Auth` makes it forget the construct's accounts (`:481-486`). A
  satellite paired as another machine gets an RPC `Forbidden` after the handshake
  (`cmd/server/satellites.rs:86-96`), which the uplink treats as a drop and retries forever.
- **The construct** gives each registration a link generation (`cmd/core.rs:492-498`). Only the
  current generation may feed the mirror or take the machine offline (`core.rs:593-623`).
- **Four transports, two setups.** TLS, memory and iroh all reach `admitted`
  (`cmd/server/mod.rs:672-737`). SSH dials from the construct and then accepts
  (`cmd/ssh/link.rs:216-266`, its own backoff at `:233-236`), and the satellite end runs
  `run_stream` with no `Reconnect` (`sat/uplink.rs:210-230`).

### 1.3 Satellite and OpenCode lifecycle

- **Startup** (`sat/lib.rs:141-614`): settle the machine, OpenCode configs, data-dir lock
  (`:368-376`), store, `Deferred::boot` of the backend, orchestrator and keep-tasks, uplink,
  serve. Shutdown drops the future; the uplink never says goodbye (`:598`, `:604`).
- **One `opencode serve` per machine**, plus a second for projects run without their config,
  started lazily (`oc/lib.rs:376-411`), session ids prefixed `restricted:` (`:97`). Each has its own
  `supervise` and `pump`. Spawn: random port, a 32-byte password per start, isolated
  `OPENCODE_CONFIG`/`OPENCODE_DB` (`oc/server.rs:185-210`, `oc/approvals.rs:97-109`).
- **Watchdog**: `ftll --watchdog` holds the server's process group and stops it when the
  satellite's pipe closes or the server exits (`oc/watchdog.rs:123-191`). The pidfile records pid,
  port and start time; a survivor is stopped only if both match (`oc/server.rs:128-176`).
- **Restarts**: on exit with backoff 1 s to 30 s, reset after 60 s up (`oc/lib.rs:485-582`); on a
  lost interrupt answer (`retirement_due`, `:501`); on new secret values, behind the restart gate
  (`sat/loadout/mod.rs:690-717`). The supervisor has three copies of "start until it works"
  (`oc/lib.rs:505-515`, `:539-552`, `:566-577`).
- **Server state is scattered**: `Shared.{connected, servers, api, client, retire, holding}`
  (`oc/session.rs:438-470`), `Restricted.{config, instance, keys_pending}` (`oc/lib.rs:99-110`),
  `Deferred.{running, pending, why}` (`sat/deferred.rs:29-36`) and loadout
  `{running, wanted, restarting}` (`sat/loadout/mod.rs:116-131`). No one type says "starting,
  up, restarting for config, down, absent".

### 1.4 Session ownership

- **Stored**: `sessions(thread PK, backend, session, mark)` (`sat/store/schema.rs:11`, `:154`),
  written through `Batch.session` (`sat/store/mod.rs:135-147`). **In memory**: `Inner.sessions`,
  session → thread (`sat/orchestrator.rs:48`). Events route by session and are dropped without an
  owner (`:1180-1183`); thread → session reads the store (`:516-530`).
- **Seven sites change the binding**: create (`orchestrator.rs:717-753`), fork
  (`manage.rs:378-387`), delete (`manage.rs:698-700`), relocate (`manage/relocate.rs:168-175`),
  `/clear` (`orchestrator/composer.rs:2040-2097`), transfer import (`transfer.rs:976-991`) and
  the simulation's halt (`orchestrator.rs:458`). Each keeps the store and the map in step itself.
- **The backend keeps its own set**, `Shared.known` (`oc/session.rs:636-655`), only ever inserted
  into (`:893`, `:898`). `tell_all` (`:724-728`) starts a task for every known session on each
  stream gap and server restart, deleted and cleared ones included.
- **Every create makes the OpenCode session before the commit** (`orchestrator.rs:717` vs `:752`;
  `/clear`, relocate and import likewise). Nothing collects a session a crash left between the two.

### 1.5 Reconciliation, outboxes, mirrors

- **Recovery entry points**: satellite startup (`orchestrator.rs:355-389`, `resume_outbox`,
  `know(marks)`), the first gate take of a thread (`orchestrator/composer.rs:545-556`), a stream
  gap (`oc/session.rs:1648`), a server death or restart (`:1649-1671`), and `owe()` after a
  withdrawal or a failed check (`:1631`, `:1714`). The read-back itself is one mechanism, bracketed
  by OpenCode's durable seq (`:3127-3253`). This part is sound and heavily simulated.
- **Durable "do it later" tables**: the satellite composer `outbox` (flags, no state column,
  `sat/store/schema.rs:88-105`), the construct `outbox` (`cmd/outbox.rs`, explicit state), and
  `git_pr_wakes`, `captain_wakes`, `queue_answers`, `chief_errands`, `autopilot_delivery`. Each is
  intent + attempt + request-id idempotency + a terminal state, written separately.
- **Mirrors** (`cmd/mirror.rs`, `cmd/core.rs:465-796`): cursor plus the event time at it,
  divergence refusal, generation-gated ingest, relay into the construct log in the same
  transaction with crash repair at open. Sound and simulated.

### 1.6 Transfer (H9)

The construct drives `Step` (Freezing → … → Done | Failed, `ftll-protocol/src/transfer.rs:40-56`),
one driver per thread (`cmd/transfer.rs:497-544`), each step under `<move>/<step>` with retries for
120 s (`:548-577`), rollback through the outbox (`:776-819`). The satellite's frozen state is in
`transfer_out` (outside the log) and an in-memory map (`sat/transfer.rs:128`, `:609-616`).
The handoff-brief fallback starts a new session on every retry (`oc/session_transfer.rs:128-136`).

### 1.7 Swarms and subagents

- **Batches** (`cmd/swarm/`): rows in `swarm_batches`/`swarm_items`, `plan::step` picks a machine,
  creates under `swarm/{batch}/{idx}/{attempt}/create` (`swarm/plan.rs:57`, `:99-125`), then
  briefs. A create whose machine went offline mid-call is requeued on the same attempt with the
  machine cleared (`:469-476`, `:889-894`).
- **The commander's background loops** (swarm `swarm/mod.rs:656-721`, captain
  `captain/mod.rs:1030-1085`, hub `hub/mod.rs:1073-1125`, scheduler `scheduler/mod.rs:880-960`)
  are one shape copied four times: plan → `Doing { running, later }` → spawn → `sleep.min` →
  `select!`, each with its own `Doing` and `IDLE`/`BACKOFF` constants. Captain says so at
  `captain/mod.rs:1028`.
- **Subagents** are OpenCode child sessions routed to their root's task (`oc/routes.rs`), not FTLL
  threads. That design is documented in ARCHITECTURE.md and covered by the simulation.

### 1.8 Tests

| Test | Drives | Seeds |
| --- | --- | --- |
| `ftll-satellite/tests/it/simulation/` | orchestrator + OpenCode backend vs a modelled OpenCode: sends, stops, gaps, server deaths, restarts, freeze and thaw | 2,000 (+500 with moves; 50,000 ignored) |
| `composer_races.rs`, `composer_recovery*.rs`, `retries.rs`, `sessions.rs` | scripted races and crash points of the composer, slots and receipts | 9 + 29 + 5 + 5 cases |
| `ftll-commander/tests/it/mirror_simulation.rs` | satellites dropping, re-linking, wiping; construct crashes | 2,000 |
| `outbox_simulation.rs`, `swarm_simulation.rs`, `captain_simulation.rs` | outbox exactly-once, batches, captains | 2,000, 150, 300 |
| `transfer.rs`, `recovery.rs` | two in-process moves, six construct crash cases | scripted |
| `apps/cli/tests/it/` `fleet.rs`, `transfer.rs`, `signals.rs`, `e2e_move.rs` | real processes: kill and restart, SIGKILL mid-move, Ctrl-C, a real OpenCode move | scripted |

Gaps: no simulation drives the link (reconnect, refusal, generations); the mirror simulation has
no moves, pins or divergence; the satellite simulation has no `/clear`, fork, delete, relocate,
export or import; the transfer driver has one crash point and no fault simulation.

## 2. OpenChamber, compared

OpenChamber (MIT, read at `b49de194`, 2026-12-17) is a Node/Bun server that owns one managed
`opencode serve` and fans its events out to browsers. It is single-machine at heart; its
"machines" are other OpenChamber servers reached over HTTP, SSH or tunnels.

**Worth taking**

| Idea | Where in OpenChamber | For FTLL |
| --- | --- | --- |
| One shared retry schedule for start and restart, one chain per outage | `opencode/start-retry.ts` | We have 17 hand-rolled retry and poll loops (§3). |
| Restart a wedged server on failed health checks, but not while sessions are busy (forced after 2 min) | `lifecycle.ts:1347-1417` | We restart only on exit or a lost interrupt. A server that answers nothing but stays alive is never replaced. |
| Explicit `upstream-unavailable` while the server is down, instead of silence | `event-stream/global-hub.ts` | Our thread view learns "OpenCode is down" only through run failures. |
| Fail fast on a rejected binary; never retry it | `lifecycle.ts:647` | Our readiness waits the full 30 s on a wrong version (`oc/server.rs:272-291`, `oc/http.rs:259-270`). |
| Adopt a surviving worker whose launch fingerprint matches | `managed-process-registry.ts` | Would let runs survive a satellite restart or update. A design change (§6, D3). |
| `git worktree add --no-checkout` and populate in the background | `git/service.ts:4991` | Faster worktree creation on big repositories. A perf item, not structural. |

**Already better in FTLL**

- **Durable cursors.** Our clients resume from a SQLite log by seq; OpenChamber's replay ring is in
  memory (2,048 events, 8 MiB) and empties on any upstream reconnect, so a restart forces a full
  client refetch.
- **Exactly-once prompts.** FTLL mints OpenCode's message id, stores it in the outbox before
  sending, and reconciles by `durable.seq`-bracketed read-backs. OpenChamber resumes a turn with a
  synthetic `resume: true` message up to 3 times.
- **Lifecycle state.** OpenChamber keeps server state in booleans (`isOpenCodeReady`,
  `isRestartingOpenCode`, …, `lifecycle.ts:60-80`); our transfer and outbox are explicit state
  machines (our OpenCode server state is not, see P5).
- **Orphan safety.** Our watchdog stops the whole process group however the satellite dies;
  OpenChamber detaches the child and relies on adoption.
- **Deterministic simulation** of OpenCode's session semantics. OpenChamber has nothing like it.
- **Multi-machine as a first-class role**, with mirrors that keep an offline machine's threads
  readable, generation-gated links and per-machine durable outboxes.

## 3. Pain points, ranked

1. **Placement is written five times** (§1.1). Swarms, `copy_for_thread`, `captain::place_for`
   and errands each pick machines by their own rule; `place_for` ignores roles and slots, errands
   ignore cordon and slots, `Place::Machine` never checks slots, so automated threads see the cap
   only at the satellite. Every new fleet rule (Draining, slots) has had to be added in several
   places, and some were missed.
2. **Swarm creates can run twice** (proved, then fixed by D1). An item placed on a machine that
   went away with no thread recorded was assumed never to have run and was placed again with the
   same request id (`swarm/plan.rs`, `observe`, and the `Unreachable` branch of `record`). A lost
   create reply was enough. Receipts are per satellite, so another machine ran it again and the
   first kept an orphan thread. The swarm simulation found it in 3 of its first 4 seeds once it
   checked for it.
3. **Seventeen retry and poll loops, no policy.** Only the two `Reconnect` users share `Backoff`. The rest
   pick their own first delay, cap, reset rule and jitter (none jitter).
   Examples: `oc/pump.rs:22-41`, `oc/lib.rs:491-578`, `oc/session.rs:2249`, `:3236`, `:4706`,
   `oc/routes.rs:182`, `cmd/ssh/link.rs:236`, `cmd/loadout/push.rs:71`,
   `cmd/credentials/push.rs:58` (a near copy of the loadout push), `cmd/executor/supervise.rs`,
   which restarts a server that crashes after a good start with no delay at all (`:374`, `:403`).
4. **New secrets can be lost while OpenCode starts.** `Deferred::restart` doesn't take the
   `starting` lock: a restart between `start`'s clone of `pending` (`sat/deferred.rs:88-99`) and
   its `pending = None` (`:105`) patches a copy that is thrown away, and still answers Ok. The
   restricted server has the same shape (`oc/lib.rs:381-386` vs `:455-470`, *inferred*).
5. **OpenCode server state has no owner type** (§1.3). Six holders across two crates; two writers
   of `Shared.connected` on separate tasks (pump and supervisor, `oc/session.rs:733-756`,
   *inferred* unordered); the pump can wait up to 5 s on the old server's client after a restart
   (`oc/pump.rs:24-40`).
6. **The session binding has seven writers and two copies** (§1.4), the backend's `known` set never
   shrinks, and sessions made before a commit that never happened are never collected.
7. **"Online" lives in three places** on the construct: the registry (`cmd/registry.rs:42`),
   `core.links` (`cmd/core.rs:88`) and `Commander.links` (`cmd/server/mod.rs:74`), kept in step by
   convention. Backend, labels and tools notices skip the generation check
   (`cmd/server/satellites.rs:379-383`), so a superseded link still draining can overwrite them
   (*inferred*).
8. **One loop shape copied four times** in the commander (§1.7), and swarm, captain and hub all
   wake on every `hub_signal` bump.
9. **"Moving" lives in three places** (`transfer_moves.step`, `transfer_out`, the satellite's
   `frozen` map) and `transfer_out` isn't in the log, so mirrors can't see it. Import takes no
   gate; an import still running past the construct's 120 s patience could commit after `abandon`
   (*inferred*, `sat/transfer.rs:1316-1320`). The import race is fixed in round 4 (T1): import and
   abandon take one turn per move.
10. **Coverage gaps** listed in §1.8, especially the link and transfer faults.

## 4. Target model

```text
construct                                 satellite
┌──────────────────────────┐              ┌───────────────────────────────────┐
│ Placement  (one policy)  │  route by    │ Admission (one gate)              │
│  eligible(m) + pick(...) │──RequestId──▶│  slots + restart hold, one place  │
│  every caller uses it    │  + outbox    │ Bindings (one owner)              │
│ Machines   (one registry)│              │  thread ↔ session, store + map    │
│  online, link generation │              │ Harness (one state machine)       │
│ Loops      (one driver)  │              │  Absent → Starting → Up → Down …  │
└──────────────────────────┘              └───────────────────────────────────┘
           all retries: ftll_retry::Backoff (one policy, named schedules)
```

- **One placement policy.** `placement::eligible(machine) -> Result<(), Why>` (roles, cordon,
  slots, online) and `placement::pick(candidates, Prefer)` with the differences made explicit
  (`Prefer::Home`, `Prefer::LeastBusy { counting }`). Every caller in §1.1 goes through it.
- **One retry policy.** A tiny `ftll-retry` crate holding `Backoff` (moved from ftll-link) and a
  stateful `Retry` (attempt, `next()`, `reset()`), with each schedule named where it's used.
  Behaviour-preserving moves keep every current number; changing them is a separate, reviewed
  step.
- **One harness state machine** per OpenCode instance: `Absent | Starting | Up | Restarting {
  why } | Down { since, error }`, owned by the supervisor and published by one watch channel. The
  pump, `Deferred`, loadout and the doctor read it rather than keeping their own flags.
- **One binding owner** in the satellite: `Bindings` wraps the store rows and the in-memory map,
  and is the only way to bind, rebind, or unbind a session; it tells the backend to forget an
  unbound session.
- **One commander loop driver**: a generic `wake::Loop<P: Plan>` that owns `Doing`, the idle
  wait, backoff and the signal, used by swarm, captain, hub and scheduler.
- **One machine registry** on the construct holding status, link generation and health, with
  every notice generation-gated.

## 5. Migration plan

Each step is one commit, keeps behaviour, stored data and the wire unchanged unless marked, and
ships alone. Status as of 2026-12-17.

| # | Step | Removes | Status |
| --- | --- | --- | --- |
| P1 | Supervisor: one `start_until_up` for its three copies (`oc/lib.rs`) | 2 duplicated loops | done, `baf4ad9` |
| P2 | `ftll-retry` crate: `Backoff` (moved from ftll-link) and `Retry`; ftll-link, ftll-client and ftll-opencode's loops on it with identical numbers | 7 hand-rolled schedules | done, `132d8ca` |
| P3 | Loadout and credential pushes through one `crate::push::follow`; SSH redial and title writes on `Retry` | 1 duplicated loop, 3 schedules | done, `0a677d9` |
| P4 | `Core::place_pinned` for the three "pinned, else Auto" wrappers | 3 wrappers | done, `1d68d3b` |
| P4b | `placement::takes_thread` for automatic and named placement, swarm `pick`, `copy_for_thread`, `captain::place_for` and errands | 3 copies of the role rule, 2 paths that skipped it | done, `d878416` |
| P5 | One harness view in the satellite. Read in round 3: `Deferred` (start config until started), `Restricted` (the restricted server's config after) and the loadout (secrets wanted and applied) hold different facts. The duplication is the health probe, run three times on three schedules (uplink 10 s within 3 s, the restart watch 15 s within 5 s, the doctor on demand). One probe publishing the latest health would serve all three, but the uplink probes the orchestrator's `Backend` while the restart watch asks the `Restarter`, and the construct's fleet tests read health from scripted backends through the uplink | 2 of 3 probes | deferred: design above, not worth forcing |
| D2 | `thread.session_bound`, `thread.frozen`, `thread.thawed` events; `sessions` and `transfer_out` rows follow them; protocol 154 | 2 tables written outside the log | done, `f08c9d9` |
| P6 | Satellite session map owned by `Inner::commit` (bind on `batch.session`, unbind on relocate and `ThreadDeleted`), the six hand-written updates gone; then the backend forgets unbound sessions | 6 writers | done, `c5ec2ad`; the backend forgetting unbound sessions is open |
| P7 | Commander `crate::wake::run` for swarm, captain and hub | 3 copies of the loop | done, `b2ea202`; the scheduler's two inner loops are different and stay |
| P8 | Backend, labels and tools notices apply only from a machine's newest link; registration writes the fleet view after the core turn. Generations stay in the core, written in the same turn as status and the live link; beside the registry's status they'd change the wire's `Machine` | a stale link overwriting fresh health | done, see round 3 |
| F1 | `Deferred::restart` takes the start lock; the restricted server's `restart` takes `keys_pending` | lost secrets | done, `3f6262d`, `aed9260` |
| F2 | Executor restart after a stop once up waits, on `ftll_retry::Retry`; only a 60 s run starts the waits over | crash loop | done, see round 3 |
| P6b | The backend forgets sessions no thread runs on (`Backend::forget_session`), from the satellite's session map | known set only grew | done, see round 3 |
| F3 | D1: in-doubt swarm creates | duplicate threads | see the D1 commit |
| D4 | "Paired as another machine" refused at the handshake (`RefusalCode::Machine`, protocol 153) | a satellite redialing forever | done, `a4f7ab7` |
| D5 | Health restarts through the loadout gate: 15 s probe, restart once idle after 2 min silent, regardless after 5 min | a silent server never replaced | done, `3881ad8` |
| T1 | Moves, re-scoped on 2026-12-17 for the prototype phase (no new simulations or e2e). A move to a machine without the project's repository copies it there first, as a new thread does, and the app offers those machines; a destination takes a move's import and abandon in turn, and refuses an import that comes after its abandon; a moved thread deleted where it went no longer shows from its source's copy. The mirror and uplink simulations written for it are parked on a local branch, unpushed | a refused move to a cold machine, an orphan copy after a slow import, a deleted thread back in the sidebar | done, see round 4 |

## 6. Decisions

Dan delegated these to the coordinator, who approved all six on 2026-12-17.

- **D1, in-doubt creates (option C).** A starting item's create is noted as sent (`swarm_sent`,
  construct `swarm` step 3) before it goes, and the note goes when its answer is recorded. With
  its machine gone, an item whose create never went is placed again at once on the same try; one
  whose create went waits for that machine for `retry.lost_after_s`, then ends that try and a new
  try (a new request id) goes elsewhere. A try that ends with its create unanswered (also by a
  cancel or narrowed machines) has the create sent to its machine again once it is back, and the
  thread its receipt names is retired. No wire change. The fault that found it: a lost create
  reply, or a link dropping mid-create, with the machine then away (`swarm/plan.rs`, `observe`).
- **D2, approved:** session binding and freeze/thaw as log events (protocol bump, mirror event
  set), after P6.
- **D3, approved, last:** adopt a surviving `opencode serve` on a planned satellite restart, after
  U7's fleet-update commits; fingerprint file 0600, any mismatch stops the server as today.
- **D4, approved:** "paired as another machine" as a variant of U7's structured refusal (protocol
  152), not a new type; protocol bump.
- **D5, approved:** health restarts through the same gate as config restarts, tested so a hung
  server is restarted and a running period is not.
- **D6, approved:** one durable-intent library over the existing outbox tables, no table merge.
