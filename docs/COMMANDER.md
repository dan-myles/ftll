# The construct and its fleet

Status: design, 2026-12-08. Written against the spine branch (`feat/spine-first-session` @ `6a06626`),
B3 Project Hub (`/tmp/b3hub/repo`, changelog through `v0.1.13-nightly.20261208.31`), Capy's Captains
docs, and the T3 Code inventory (`/tmp/t3code-inventory.md`).

## 0. Direction

The user's direction, verbatim:

> build it aroudn this idea of a commander machine, that will know of all machines and all project managers will live on the commander machine, they can be on the same machine as well, this is sort of like b3 code for long term project management, dreaming, etc, i want u to implement pretty much everything from b3 code as well https://b3hub.dev/ their project hub feature, it assumes local machiines but is tailscale compatible as well, this will make it cleaner in the long run, and then u can hook up as many machines as you want to sort of run threads etc, this commander machine will also have all like context etc, long term context, artifacts, mcp config, skill config, all of that lives on this machine
>
> we will eventually sell a commander machine as a hosted service, but yeah we want a self hosted version right now! where we can just have these sort of capy captains feature but that we can long term captains and or swarms that handle features, automations that spawn threads etc! stark difference here but we want sort of this orchestrator capabilities to be a first class feature, FTLL will basically be built around this commander machine,
>
> this means we will probabyl end up shipping like an app, and then also a headless CLI, to sort of start servers and host commander machine etc, but yeah then also headless cli for satellite machines etc, and then sort of we can have a machine thats a satellite or commander, but yeah build this out completely, make smart choice, refer to fable for architecture design advice, keep going until we have a usable product please

And the clarification:

> but yeah b3 project hub doesnt have this sort of commander idea, this is my idea, but i want it really bad, but also b3 has a LOT of changes to make sort of these long term orchestrators possible, so yeah we have some original ideas here but also taking some features from open source projects !

Standing decisions that still hold: native Rune only (no webviews, no Electron); no extra
infrastructure (no hosted relay, cloud or accounts; iroh with the construct's own relay, SSH to
bootstrap); native and fast; OpenCode
behind the `Backend` trait and no FTLL agent loop; no CLIProxyAPI; account switching is the user's
choice and auto-rotation is opt-in; the UI never touches a machine; SQLite event log with UI state as
a fold.

### Where each idea comes from

| Idea | Origin |
| --- | --- |
| Construct and satellite topology, one construct that owns every project, captain, memory, artifact and config; satellites that only execute; satellites dial out; the construct as the only thing a client talks to | **FTLL original** (the user's design) |
| One decision queue across every project, captain and thread on every machine | **FTLL original**, built from B3's Outbox and Capy's "Needs you" |
| Swarms as a construct primitive with placement across satellites | **FTLL original**, after Capy's captain fan-out |
| Config (MCP, skills, agent profiles, secrets) owned centrally and pushed to machines | **FTLL original** |
| Project manager per project, inbox and wake loop, circuit breaker, session rotation, context injection, memory files with revisions, facts vs laws, habits, dreaming, Board, Outbox, attention policy and quiet hours, artifacts with comments, timers, cross-project messages, hub export | **B3 Project Hub** (MIT) |
| Captains as long-lived owners of a feature or area, crew threads, the captain's Drive (`AGENTS.md`, `CREW.md`, `NOTES.md`), promote/demote a thread, "crew runs on", read-only planner | **Capy** |
| Event log and projections, shell and thread streams, pairing with scoped tokens, thread transfer as a git bundle, scheduled tasks, `delegate_task`, outside agents over MCP | **T3 Code** (already the spine's model) |

## 1. Roles and topology

### 1.1 Decision: two roles, one headless binary, one app

- One machine runs the **construct**, the AI that manages the fleet and its projects.
- Each machine that runs agents has a **satellite**.
- One headless binary, `ftll`, contains both roles. `ftll up` runs both in one process, `ftll construct`
  and `ftll satellite` run one each. The original `ftll commander` command still works. The GUI is a separate binary, `ftll-desktop`, shipped as
  `FTLL.app`; it contains no role and embeds a copy of `ftll` to start when nothing is running.

Why one binary: a role is a library (`ftll-commander`, `ftll-satellite`), so "both on one machine" is
two libraries in one process joined by an in-memory link, and there is one thing to install, version
and put in a service unit. Why the app is separate: headless machines must not link Rune and a GPU
stack.

### 1.2 What each role owns

| Construct owns | Satellite owns |
| --- | --- |
| Machine and device registry, pairing, tokens | Checkouts and worktrees on its disk |
| Projects (logical) and which machines hold a checkout of each | Its threads' event log: runs, items, streamed text |
| Thread directory: which machine has which thread | `opencode serve` and the OpenCode sessions |
| Project managers, captains, swarms, crew membership | Terminals (PTYs), git, file reads and writes |
| Hub state: inbox, Board, Outbox, memory, artifacts, dream runs | Its OpenCode's copy of the accounts in its scope |
| Automations and their scheduler | The local FTLL MCP endpoint its agents call |
| MCP config, skills, agent profiles, secret store, provider accounts | A cache of the config bundle the construct pushed |
| A mirror of every satellite's thread log | |

A satellite holds nothing that cannot be rebuilt or re-pushed except its checkouts and its thread log.

### 1.3 Decision: a thread's log lives on its satellite; the construct mirrors it

The **satellite's log is the source of truth for a thread**: its runs, items, title, archive state,
everything the spine and the four in-flight units already write. Reasons: the agent runs there and
must keep running when the construct is unreachable; the OpenCode session is there; and that log,
with receipts and replay cursors, is already built.

The **construct keeps a full mirror** of every satellite log, pulled over the same cursor mechanism
(`subscribe_log { after }`, §2.1), and applies the same projection fold. Reasons: clients talk only
to the construct, so it must be able to serve any thread; an offline satellite's threads stay
readable and searchable; and captains read crew transcripts from the construct without a network
round trip per read.

Machines › Details shows **Last mirror** for the satellite's current log. The Construct records
when it commits new events. A heartbeat, reconnect or replay of events it already has leaves that
time alone. Until it has a recorded time, the page shows **Unknown**.

The **construct's own log** is the source of truth for everything in the left column above. It never
contains transcript items.

Stream mapping the client sees:

- **Shell stream** = the construct's log. Satellite events with `in_shell()` are re-emitted into it
  with a construct `Seq`, so the sidebar is one ordered stream across all machines.
- **Thread stream** = the mirror of that thread, in the origin satellite's `Seq` space.
  `ThreadSnapshot` gains `log: LogId` (the origin log). A cursor from another log is void, which is
  how a client notices a thread moved machines and re-snapshots. This reuses the rule the client
  already has for `Welcome.log`.

Latency: a text delta goes satellite → construct → client. The construct appends the batch to the
mirror and publishes in the same step the satellite already does, so the added cost is one loopback
or LAN hop. Budget: under 2 ms added on LAN, measured in unit C4 (§7).

Rejected: construct as sole source of truth with stateless satellites (a construct restart would
kill every run, and every delta would need a durable round trip before the agent could continue).
Rejected: clients merging N satellites themselves, the spine's old plan (offline machines vanish,
captains have nowhere to live, and a hosted construct could not reach satellites behind NAT).

### 1.4 One machine running both roles

`ftll up` starts construct and satellite in one process. They use the same link code over an
in-memory duplex instead of a socket: no port, no TLS, no token. The satellite registers as the
**home satellite**. Data lives side by side: `~/.ftll/commander/` and `~/.ftll/satellite/`
(`FTLL_DATA_DIR` moves the parent). A fresh install is exactly this, so the single-machine product
never shows the word "satellite" until a second machine joins.

### 1.5 Decision: the app is a client of the construct only

The app holds one connection target: the construct. It never dials a satellite.

- Chat, sidebar, hub, config: the control connection.
- Terminals, large diffs, file contents, artifact blobs: **lanes** (§2.5), separate connections to
  the construct that it relays to the satellite without touching SQLite. A stalled terminal cannot
  block chat because it is not on the same socket.

Reasons: satellites dial out and may be unreachable from the app (NAT today, hosted construct
tomorrow); one trust relationship per device instead of one per machine; and with both roles in one
process the relay is a memory copy. A direct app-to-satellite lane is left possible, not built: the
`lane.open` reply carries a `route` field that is always `relay` for now.


### 1.6 A Mac that is only a client (O2, 2026-12-14)

The usual construct and satellites are always-on machines (a Mac mini, a Linux box, a build
host), often with no app. A MacBook that only drives them is a **client**: it runs the app and
nothing else. On first launch the app asks what the Mac is for before anything starts
(`ftll_client::role`). A client starts no `ftll up`, no OpenCode, no service and listens on no
port. It keeps its pairing (the token and iroh key in the keychain, `commander.json` and
`role.json` in `~/.ftll/client`), and its threads run on the construct's satellites.

A client finds constructs on its LAN through the mDNS FTLL endpoints already use: a construct
listening beyond loopback puts `ftll-commander:<name>` in its announcement's user data
(`ftll_link::nearby`), and the app browses without announcing or binding an endpoint. Choosing one
asks to join with no code (`Credential::Ask`, `ftll_client::remote::ask_in`). The construct holds
the device as pending, both sides show the same six words, and someone approves it on the
construct's Machines screen. Asking goes over the LAN, since the construct's relay carries only
devices it knows. Away from the LAN, a pairing link (or its QR) works over the relay as before. A
client never runs its construct's setup: that is the construct's own.

The app always says which construct it is connected to, and how (`ftll-ui` `connection`). The
sidebar shows the host and route, for example “Iris · LAN · 4 ms” for a client connected to
`iris.local:7420`. On the host it says “This Mac runs your construct”. When the link drops,
the client shows “Reconnecting to Iris…” or “Offline”.
The client reports the route and round trip it sees (`Update::Link`). A strip across the content
counts a reconnect's seconds and tries, then after 30 s says what still works offline, and says
"Back" for a moment on return. As soon as the link drops, the app disables approval buttons
and shortcuts in threads and the Inbox. Each button explains why. They work again as soon as
the link returns. The lamp's card has the construct's name, build, key, route, round
trip and uptime, a line when this app and the construct run different versions, "Change
construct…", and on a client "Disconnect". Settings › This Mac shows the same facts.

In Machines, Apps marks the current device as "this app (you)". The construct sets `Fleet.you`
from the subscribing link, so two apps can have the same name. A paired app gets its own device
ID even without admin access. Only admins get the device list. A local owner has no paired ID.

## 2. Wire and trust

### 2.1 One protocol, two links

`ftll-protocol` stays JSON lines with the existing `Hello`/`Welcome`, `Request`/`Reply`/`Error`,
`Stream` framing. Version goes to **3**. Changes:

1. `Hello` gains `role: "client" | "satellite"` and `auth` (§2.2). `Welcome` gains `role` of the
   answerer.
2. **The satellite link is symmetric.** Either end may send `Request`. The construct sends the
   existing machine commands down (`thread.create`, `message.send`, `run.interrupt`,
   `approval.respond`, the composer and sidebar commands, later git and terminal). The satellite
   sends **uplink requests** up: `hub.tool_call` (an agent's MCP call, §3.7), `config.fetch`,
   `blob.get`/`blob.put`.
3. New subscription `subscribe_log { after: Option<Seq> }` on the satellite link: every event in the
   satellite's log, in order. This is the replication feed for the mirror.
4. **The client link is the machine protocol plus construct modules.** A client sends the same
   commands it sends today; the construct routes each to the machine that owns the thread or
   checkout. This is the migration path in §5: `ftll-client` and `ftll-ui` do not change to keep
   working.
5. Additive model fields, all `#[serde(default)]`: `Thread.machine`, `Project.checkouts`
   (`[{ machine, path }]`), `ThreadSnapshot.log`.

New protocol modules, one file each, each owned by one unit:

| Module | Holds |
| --- | --- |
| `link` | `Hello`/`Welcome` extensions, roles, auth, uplink requests |
| `machine` | `Machine`, `Device`, status, pairing commands and events |
| `placement` | checkouts, thread placement, `thread.move`, delivery mode |
| `lane` | `lane.open`, lane kinds, blob ids |
| `config` | MCP servers, skills, agent profiles, secret refs, bundles, `config.apply`/`config.applied` |
| `hub/{project,inbox,board,memory,artifact,outbox,dream}` | Project hub commands, events, snapshots |
| `automation` | timers, triggers, actions |
| `captain` | captains, crews, swarms, drive files |

To stop parallel units colliding in the `Command` and `Event` enums, unit C4 adds one wrapping variant
per subject up front (`Command::Hub(hub::Command)`, `Command::Captain(..)`, and so on, with dotted
wire names `hub.board.create_task`). Later units edit only their own module.

New subscriptions on the client link: `subscribe_hub { project, after }` (hub state for one project,
snapshot then events) and `subscribe_fleet { after }` (machines, devices, config drift, the decision
queue). Both read the construct log with the same cursor rules as the shell.

### 2.2 Pairing and auth with no hosted infrastructure

| Link | Encryption | Authentication |
| --- | --- | --- |
| In-memory (`ftll up`) | none needed | none needed |
| Loopback TCP (app on the construct's machine) | none | a token in `~/.ftll/commander/local.token`, mode 0600 |
| LAN TCP | TLS 1.3 (rustls), self-signed construct certificate, **pinned** by fingerprint at pairing | device token |
| SSH (`ssh host ftll satellite --stdio`) | SSH | SSH; the link is trusted as the SSH user |

- **Construct identity.** `ftll construct` generates a certificate on first run. Its SHA-256
  fingerprint is the construct's identity; `Welcome.log` remains the log identity.
- **Pairing code.** `ftll pair` (or the Machines screen) prints a one-time link and QR:
  `ftll://<host>:<port>/#<code>.<cert-fingerprint>`, 15-minute TTL, single use, bound to a role
  (`client` or `satellite`) and, for clients, a scope set. The joiner connects, pins the fingerprint
  from the link, and sends the code in `Hello.auth`.
- **Device token.** The construct answers a valid code with a 256-bit token, stores only its hash
  with the device's name, role, scopes and created/last-seen times, and never shows it again. The
  device keeps it in the OS keychain (file 0600 where there is none). Later connects send
  `Hello.auth = token`.
- **Scopes** for clients, narrowing only, after T3: `read`, `operate` (send, approve, terminals),
  `admin` (pair, revoke, config, secrets). Satellites have one fixed capability set.
- **Device approval.** A device that connects with no code (typed address, or the construct's key alone)
  lands in `pending`. An `admin` client or `ftll devices approve <id>` admits it, after comparing a
  6-word phrase derived from both sides' keys shown on both screens.
- **Revocation.** `device.revoke` deletes the token hash and drops that device's live links in the
  same transaction. A revoked satellite's mirror stays readable; its threads show as stranded and
  can be transferred if the machine is paired again.
- **No Tailscale (T1, user, 2026-12-14: "I don't want it to be dependent on tailscale
  whatsoever").** FTLL doesn't name, call or special-case it. A machine on a VPN of any kind is
  just another interface to iroh, which finds a direct path over it when one exists. N3/S5's
  `tailscale whois` auto-approval and F3's `--listen tailscale` were removed; a person approves
  every device that asks. `--listen tailscale` in old service flags and a `tailnet` choice in
  `reach.json` read as `lan`, and the stored `machines.tailscale_approve` value is deleted
  (settings step 2).
- **No accounts.** A hosted construct later puts an account layer in front of the same listener and
  swaps the self-signed certificate for a real one. Satellites and clients still dial out to it with
  a token. Nothing in this section changes shape.

As built (unit C3):

- **One port, two speeds.** The construct reads the first byte of each connection: a TLS handshake
  record (`0x16`) gets TLS 1.3 (rustls on aws-lc-rs, which prefers a post-quantum key exchange);
  anything else is a plaintext link, admitted only from loopback. `--listen lan` binds `0.0.0.0` on the same port.
- **Chosen in the app (F3).** Without `--listen`, the construct listens where the app last chose
  (`machine.reach`: this machine only, or other machines), kept in `reach.json` in its folder. A
  change rebinds at once: the old listeners stop accepting (links already open stay), the new ones
  take the same port, and the iroh endpoint and the construct's relay move with them (iroh links
  reconnect on their own). If the new address can't be bound, the old one is bound again and the
  change is refused with the reason. `--listen`, or a listener handed over by a parent, fixes it,
  and `machine.network` says why (`reach_fixed`).
- **`Hello.auth` is `<kind>:<secret>`**: `local:`, `token:`, `code:<code>:<token>` or `ask:<token>`.
- **The device makes its token** and sends it with the code, instead of the construct answering
  with one. The construct still stores only its hash, the secret crosses the wire once, and a
  `ftll join` whose answer was lost can retry with the same code and token and be admitted as the
  same device (the code stays single use for anyone else). `Welcome` needs no new field.
- **The phrase** is six words from a 256-word list, indexed by the first six bytes of
  SHA-256(`ftll-compare-v1`, construct fingerprint, SHA-256 of the device's token). The device
  derives it from the certificate it saw, the construct from its own.
- **`ftll pair` and `ftll devices` talk to the running construct** over loopback with the local
  token, so a revocation closes links the construct holds. Device ids are `dev_` and 8 base32
  characters; commands also take a device's name when only one device has it.
- **Keychain.** macOS Keychain through the Security framework; on Linux the Secret Service through
  `secret-tool` (secret on stdin) when it and a session bus exist; otherwise a 0600 file under the
  device's data folder. `FTLL_KEYCHAIN=file` forces the file (tests, headless servers).
- **Bounds.** Pairing links last 1 s to 1 day; at most 64 unused codes and 16 pending devices at
  once; pending devices are forgotten after a day; device names are 1 to 64 printable characters.

As built (unit N1, iroh):

- **iroh beside TCP.** `ftll construct` and `ftll up` run an iroh endpoint (iroh 1.6, QUIC on UDP
  at the link port) keyed by `iroh.key` (0600) in the construct's data folder, next to the TCP
  listener. `--transport iroh` (the default) makes pairing links iroh's; `--transport tcp` names
  TCP and TLS, and devices that paired over TCP keep working either way.
- **One QUIC connection per link**, ALPN `ftll/1`. The dialer's first stream carries the framing;
  each lane is a stream of its own, opened by the side that accepts the ticket, which writes
  `LANE_ACCEPT` first. Lane frames (credit, data, end, reset) travel only on their lane's stream,
  so a lane never waits behind another or behind control frames. The control stream has the
  higher QUIC priority. On a connection whose round trip is under 5 ms a lane grants 256 KB
  rather than 1 MB: there, in-flight lane bytes are only queueing ahead of chat.
- **Identity.** The construct's identity over iroh is its key (`EndpointId`). Pairing links are
  `ftll://<key>?relay=<url>&addr=<ip:port>#<code>` (`relay=n0`, `relay=pub:<url>` for a relay the
  user runs, none for `off`); the key alone (`ftll://<key>`) asks to be approved. QUIC's handshake
  proves both keys, so there is no fingerprint. Credentials (`code:`, `token:`, `ask:`) are
  unchanged and travel inside QUIC.
- **Devices are bound to their key.** `ftll join` makes a fresh key per pairing and keeps it in the
  keychain beside the token (`<commander key>.<role>.<name>.iroh`). The construct records it
  (`trust` step 2); the token works over iroh only from that key. The comparison phrase for a
  device that asked over iroh is SHA-256(`ftll-compare-v2`, construct key, device key).
- **Revocation at QUIC.** Revoking a device keeps its key in `revoked_keys`. An iroh hook refuses
  that key right after the QUIC handshake, before any stream is read, closing with code
  `0x46540001` and the refusal as the reason, which the dialer reports as a refusal and does not
  retry.
- **The construct's relay** (`iroh-relay` in process) serves HTTPS on the link port plus one
  (`--relay-port`) and QUIC address discovery on the same UDP port. Its certificate is
  self-signed around the construct's own Ed25519 key; devices accept it only when its handshake is
  signed by the key they dialed, so the key pins the relay too, and no domain, ACME or CA is
  needed. It admits only the construct itself, its devices' keys, and devices presenting an open
  pairing code's hash (`ftll join` before it has paired).
- **Relay modes** (`--relay`): `auto` (the default) uses the construct's relay when other machines
  can reach it (a public address, a VPS, a shared 100.64.0.0/10 address) and n0's relays and DNS when they
  can't (a private LAN address), re-checked every 30 s with a logged switch; `commander` never
  touches n0; `n0`; a relay's URL; `off` (LAN and direct only). mDNS announces the construct on
  the LAN unless it listens on loopback. In `commander` mode there is no n0 relay and no n0 DNS:
  links carry the addresses.
- **Keeping up.** A satellite dials its construct by key over one endpoint that follows network
  changes, and after each link asks `machine.reach` where the construct is now, keeping the answer
  in `commander.json`.
- **Seeing it.** `machine.network` (scope `read`) reports the key, relay mode and whether the relay
  is reachable, and every live link's route: direct, LAN, relayed through the construct, or
  relayed through n0, with how long. `ftll machines` and `ftll doctor` print it; doctor says so in
  a sentence when a link has sat on n0's relay for a minute.

Decision (T1, 2026-12-14): **iroh is the one path between machines.** The user: "We should be
using iroh for a lot of this stuff instead of tailscale. I don't want it to be dependent on
tailscale whatsoever".

- **Apps, satellites, lanes and fleet traffic go over iroh.** Pairing links are iroh's by default,
  and an SSH `--install` pairs over iroh too. One QUIC connection per link keeps every path it
  finds (direct, LAN, the construct's relay, n0's only in `auto` when nothing else reaches) and
  moves between them without reconnecting. These paths are the "ordered routes": a dead direct
  path costs one path timeout (about 15 s on loopback), not a reconnect, so nothing is resent.
  When every path is gone for longer than QUIC's idle timeout (a laptop asleep, no network),
  the connection closes and the existing reconnect loop resumes from the cursor; receipts and
  the Outbox keep a resend from running twice (§2.3). iroh follows network changes itself
  (`Endpoint::network_change` is safe to call any time).
- **TCP and TLS stay for two things only:** this machine's apps over loopback (with the local
  token), and devices already paired over TLS, which keep working without pairing again. `ftll
  pair --transport tcp` still makes a TLS link for a LAN where UDP is blocked and no relay is
  wanted. The ordered TLS `--fallback` addresses (#330) are gone: one pinned address per TLS
  pairing, and `ftll join --fallback` says to pair over iroh. Old `commander.json` files keep
  their `addrs`; a TLS pairing ignores them.
- **SSH bootstraps.** `ftll machines add --ssh` reaches a machine with the user's own SSH, copies
  the build and starts it. With `--install` it pairs over iroh and the machine dials back on its
  own. Without `--install`, the construct keeps the SSH session as the link (route `ssh`). This
  stays as the exception for a machine the user won't put a service on: it needs no inbound path
  and no relay, and it uses only SSH the user already has. It is not a failover route: the
  machine has one link, and the construct opens it again when it drops.
- **Failover guarantees are unchanged.** A path change inside a connection is invisible to the
  link; a closed connection is a reconnect with resume, routed commands keep their request ids,
  and Outbox entries once sent are only resent, never run twice.
- **Evidence.** `routing::the_direct_path_dies_mid_turn_and_the_turn_finishes_once_through_the_commanders_relay`
  (real fleet; the app's only direct path is a UDP proxy cut mid-turn: the construct reports the
  link `relayed via the construct`, one user message, one reply, every delta once), and
  `ftll-link`'s `failover::a_link_moves_to_the_relay_when_its_direct_path_dies_mid_stream`
  (500 requests across the cut and a network change, each once, on one connection).
- **What Machines shows.** Each link's route as the construct sees its selected path now: on
  this machine, direct on the LAN, direct, relayed through the construct, relayed through n0, a
  relay the user runs, or over SSH.

### 2.3 Reconnect, resume, offline satellites

- **Satellite → construct**: the satellite owns reconnecting (jittered backoff, as `ftll-client`
  does today). On `Welcome` the construct re-issues `subscribe_log { after: <mirror cursor> }`. A
  satellite whose `LogId` changed (wiped data) gets a fresh mirror; the old one is kept read-only.
- **A satellite restored from an older backup** keeps its `LogId` but its log went backwards. The
  construct sends the time of its cursor's event with `subscribe_log`; a satellite whose log ends
  before the cursor, or holds another event there, refuses with `Conflict`. The construct then
  stops following it (`Machine::diverged`, a `machine.diverged` event; the link stays up) and
  `ftll machines` says so. `ftll machines remirror NAME` (admin) is the user's consent to start
  over: the old mirror file is set aside, its threads leave the sidebar, the feed starts from the
  log's beginning, and a client cursor from the old mirror (at or before the mirror's `floor`) gets
  a snapshot.
- **Runs survive the construct.** A satellite with no uplink keeps running its agents and appending
  to its log. Nothing is buffered specially: the log is the buffer.
- **Commands to an offline satellite.** Every routed command carries `delivery`:
  - `now` (the UI's default): fails fast with a new `ErrorCode::Unreachable`. The UI shows the
    machine offline and offers "send when it's back" or "move this thread".
  - `when_online { ttl }` (captains', automations' and swarms' default): stored in the construct's
    per-machine command outbox with its original `RequestId` and sent on reconnect. The satellite's
    receipts already make a resend safe.
- **As built (unit C4b).**
  - `delivery` rides `ClientRequest` beside the id (`now` is left off the wire). A routed command
    goes under the client's own `RequestId`; the satellite's reply or error comes back unchanged.
  - A link that drops while a `now` command is in flight answers `Unreachable` too, saying it may
    have run; the app's "Send when it's back" resends under the same request id, so it runs once.
  - The outbox is the construct table `outbox`, written in the same transaction as its events
    (`placement.queued`, `placement.delivered`, `placement.expired`). Delivery is one entry at a
    time per machine, in queue order, on each new link. An entry is marked sent before it goes and
    finished only by the satellite's answer; **an entry once sent never expires**, since it may
    have run, so it is resent (and answered from the satellite's receipt) however late. `ttl` is
    1 ms to 7 days; a machine holds at most 1,000 queued commands. A repeat of a queued request id
    answers `Reply::Queued`, and after delivery the satellite's answer.
  - `ftll up`'s home satellite starting is not offline: until it first links, a `now` command for
    it waits (up to 60 s) instead of failing.
  - Logical projects share one id across machines: `placement.project_add { path, machine,
    project }` sends a satellite `project.attach`, which makes its project under that id. The
    construct merges copies by id (the earliest-made names it) and fills `Project.checkouts` and
    `Thread.machine` in everything it serves; mirrors stay byte for byte the satellites' logs.
  - `placement.thread_create { …, on: auto | machine }`; plain `thread.create` is `auto`: the home
    satellite when it holds a checkout, else the online one with the fewest runs going. New things
    with nothing to go by (`project.add`, `scratch.create`) go home.
  - Replies naming a new thread or project wait (up to 5 s) for the mirror to have it, so a client
    can follow a thread straight after creating it through the construct.
  - `thread.search` is answered from every mirror, offline machines' included; `thread.reorder`
    across machines is split per machine.
  - Non-log stream items (git status) reach a construct's thread subscriber through
    `subscribe_live { thread }` on the owning satellite, resubscribed on each new link.
- **Hub tool calls while the uplink is down** fail with a retryable MCP error that says so. Agents
  are told in their instructions to retry or carry on.
- **Client → construct** is unchanged from the spine: resume shell, fleet, hub and thread
  subscriptions from cursors, resend unanswered commands.
- **Machine status** is derived, not stored: `online`, `offline since`, `config drift`, `opencode
  down`, load (running runs, CPU, memory in a 10-second heartbeat that is not written to the log).

### 2.4 Thread transfer between satellites

Adopted from T3's git-bundle handoff, orchestrated by the construct because satellites never link to
each other. `thread.move { thread, to }`:

1. **Quiesce** the source: refuse while a run is going unless `interrupt: true`.
2. **Export** on the source: transcript (the thread's events), a git bundle of the thread's branch
   with its unpushed commits, uncommitted edits as a temporary commit on a hidden ref (never on the
   branch), and the OpenCode session from `/api/experimental/session/{id}/export`.
3. **Carry** the bundle source → construct → destination over a blob lane.
4. **Import** on the destination: ensure a checkout (clone from the project's remote if none), make
   a worktree from the bundle, restore uncommitted edits to the working tree, import the transcript
   under the same `ThreadId`, and import the OpenCode session
   (`/api/experimental/session/import`). If the session import fails or the destination has a
   different backend, start a fresh session primed with a handoff brief built from the transcript
   (T3's portable handoff).
5. **Flip** `thread.machine` on the construct and emit `thread.moved`. The source marks its copy
   `moved { to }` and read-only; it is deleted after the destination acknowledges, and its worktree
   is removed only if clean.

Every step is a command with a receipt, so a move interrupted at any point resumes or rolls back by
replaying. Session export and import are experimental endpoints in OpenCode 2.4.6; the handoff-brief
path is the guaranteed one and the import is the upgrade.

**As built (unit H9).** Code: `ftll-protocol/src/transfer.rs`, `ftll-commander/src/transfer.rs`,
`ftll-satellite/src/transfer.rs`, `ftll-opencode/src/session_transfer.rs`,
`ftll-ui/src/machines/transfer/`. Protocol 46.

- **Commands.** Clients send `thread.move { thread, to, interrupt }`, answered `transfer.moving` once
  the move is recorded. The steps are the construct's own commands to its satellites, under
  `<move>/freeze`, `/export`, `/import`, `/release` (and `/thaw`, `/abandon` to roll back); a
  satellite takes them only from its construct's link, and a construct refuses them from clients.
- **One move per thread.** `transfer_moves` (construct subject `transfer`, step 1) keeps each
  thread's latest move. A repeated request id gets its move; another request for the same thread
  joins the move going (same destination) or is refused (another). The destination must hold a
  checkout of the project, and both machines must be online to start.
- **Freeze.** Under the thread's composer gate the source refuses a running thread (unless
  `interrupt`, which stops the run and waits for it to end), an open ask or subagent card (OpenCode
  can ask on its own, with no run), a non-empty queue and an unconfirmed delivery, then records
  the thread frozen with a `thread.frozen` event, which keeps `transfer_out` (satellite subject
  `transfer`, step 1); a thaw or release logs `thread.thawed` (protocol 154), so mirrors see both.
  From then on every command that changes the thread is refused, and a message is refused where it
  would be admitted, under the same gate.
- **Export.** The manifest (thread, runs, items, message ids, attachment bytes, `session_from`,
  usage, and OpenCode's `GET /api/experimental/session/{id}/export`) and a git bundle: the thread's
  HEAD on `refs/ftll/transfer/<move>/head`, its uncommitted work (a temporary index, as checkpoints
  take it, committed as FTLL) on `.../edits`, never on a branch. The bundle leaves out what
  `origin`'s default branch has; the destination fetches `origin` when it lacks it, and the move
  fails saying so when it still does. Both go into the source's blob store.
- **Carry.** The construct fetches both blobs on blob lanes into its own store (size and SHA-256
  checked), then puts them to the destination.
- **Import.** A worktree on the thread's branch name (or `<name>-moved`, when taken), recorded in
  the repository's config before `git worktree add` so a retry finds it; the edits restored with
  `git restore --source`, unstaged. Then one transaction: `thread.imported { thread, runs, items }`
  under the same id, its session, message ids, attachment rows and the `transfer_in` row. The
  session: `POST /api/experimental/session/import` at the new folder (OpenCode keeps the session's
  and messages' ids, so rewind and forks still line up; a 409 on a retry is the same session), or,
  when there is no export (another harness) or the import fails, a fresh session whose agent gets
  a brief of the conversation (newest turns first to fit 48 KB) as the session instruction entry
  `ftll-handoff`; the thread then starts a new session at its next ordinal and says why
  (`Move::note`).
- **The thread is on one machine at every point.** A moving thread is pinned to its source log: a
  copy in another log (the destination's import before the switch, the source's after it) never
  enters the directory, the sidebar (one copy, from the directory's log) or the shell stream (its
  relays are dropped). The switch moves the pin and the directory and relays the destination's
  thread into the shell stream in one transaction; only then is the source told to release, through
  the outbox if it is away. Release removes the worktree (the edits stay on the hidden ref there)
  and deletes the thread and its session. A failure before the switch rolls back: `abandon` on the
  destination, `thaw` on the source, both through the outbox.
- **Crashes.** Each step is recorded once done; a construct that opens drives on every move not
  done. A step sent again is answered from the satellite's receipt. The test seam that stops a
  driver at a step (`transfer.halt` in the data folder) is compiled only with the construct's
  `test-seams` feature, which only `ftll-cli`'s tests turn on.
- **Simulation.** The satellite simulation's mix with moves (`random_histories_with_moves_…`)
  freezes and thaws threads among its sends, stops and restarts, and checks that no message sent
  to a frozen thread is admitted or reaches OpenCode; 500 seeds in the gate.
- **Clients.** Each thread's latest move (going, or ended within a day) is in the fleet
  (`Fleet::moves`). A thread subscription follows a moved thread: the construct sends a snapshot
  from the new log on the same subscription, never the source's delete. `subscribe_thread` names
  the log its cursor belongs to (`log`), so an app that was away during a move gets a snapshot
  instead of resuming the old log's cursor in the new one.
- **The app.** "Move to machine…" in the thread menu and palette (`thread.move`) lists the
  machines with a checkout. Pick a destination, then confirm. A refresh keeps the choice by
  machine ID. Both ends must be online and a running turn stops only after confirmation.
  The strip above the composer follows each step, then reports whether the full session
  moved or the agent started from a brief. If the move fails, it shows where the thread
  stayed, the error and Retry move.
- **Not built.** Cloning a checkout on the destination when it has none (refused, saying so);
  commands queued in the outbox for the source while it moved go there and are refused.

### 2.4.1 Several repositories in one thread

A project can group checkouts that are already
registered on a satellite. For example, the Store project can put its own repository at
`apps/shop` and the Inventory project at `services/stock`. A new thread gets a private
folder containing both Git worktrees. OpenCode, the terminal and the file browser open
at that folder. Edits in the two repositories belong to one turn.

**What the user chooses.** Settings › Worktrees stores an ordered list of project IDs
and relative folders for a project. The first entry names the project itself. The
construct chooses a machine that holds every checkout. It includes the layout in
the creation request so an earlier settings bundle cannot change what gets created.
An admin can also use `ftll_settings` with `action: "set"`, `key: "worktrees.repositories"`,
`level: {"on":"project","project":"shop"}` and
`value: [{"project":"shop","folder":"apps/shop"},{"project":"stock","folder":"services/stock"}]`.
Use the registered project IDs in place of `shop` and `stock`. Removing the
setting restores ordinary single-repository creation. A thread keeps the layout it
started with, even after the setting changes. A move uses those same IDs to find local
checkouts on the destination. A path on one machine never chooses a checkout on another.

**Creating a thread.** A layout holds two to eight distinct repositories. The satellite
requires a checkout for every member, verifies that each is a repository root with a
commit, and rejects duplicate Git common directories. Folder names are relative,
case-insensitively unique, and cannot overlap, leave the root or name Git metadata.
The satellite holds the repository locks in canonical common-directory order. It
prepares one worktree per member from that checkout's HEAD under an FTLL-owned root.
The request ID identifies the root and the branches across retries. A partial set
cannot start a session. Only the complete set goes into `thread.created`. An old thread
without a layout keeps its current checkout and its single-repository behavior.

**Git and history.** The root is a container. Status counts and diffs cover every
member and prefix paths with the member folder. Branches, commits, remotes and pull
requests belong to individual repositories. An operation that requires one repository
must have an unambiguous target. No operation should silently choose a different
repository because a member is missing. The satellite checks each registered worktree
against the corresponding project's Git common directory before use.

**Checkpoints and rollback.** Capture each member with a temporary index, including
untracked files and respecting its ignore rules. Pin each tree in its own repository.
Publish the ordered set in one SQLite checkpoint row only after every capture succeeds.
A restore plan covers the entire set. Its confirmation identifies the exact current
trees and layout. After taking the thread and repository locks, recheck every member
and reject the whole request if anything has changed. Save the trees being replaced
as one undo record. Prepare the restored contents in a private sibling of the root,
preserving the worktree links, ignored files and real indexes. Publish by exchanging
the two directories on the same filesystem. A failed preparation leaves the original
root in place. Record the operation before publication so recovery can distinguish a
completed exchange from an unstarted one and never repeat it. Undo follows the same
path. A filesystem without atomic exchange must refuse the operation before changing
any member. Existing open file descriptors can still refer to the old directory.

**Moving.** Use the freeze, import, switch and release sequence in §2.4 once for the
whole thread. Export a bounded set of bundles with member IDs, heads, edits and
checkpoint history. Check the full set and its prerequisites on the destination
before making any worktree visible. Record a successful import with the session,
history and all member paths in one transaction. Before the switch, a failed move
abandons only the destination's own preparation and thaws the original. After the
switch, the destination owns the entire set. A retried release only finishes cleanup
on the source.

**Cleanup.** An archived thread is eligible only if every worktree belongs to it,
is clean, has a recoverable branch, and is unused. Unmanaged files in the container
block removal. Record the full branch set and park the root as a unit. Retire the
parked worktrees under a private name, keeping the branches. Recovery finishes
interrupted retirement before reuse. Reopening recreates every member before the
thread can accept work. Never remove an original project checkout.

**Evidence.** Exercise two real local Git repositories with custom folders and
identically named files. Test missing and dirty members, stale plans, repeat requests,
crashes around publication and ownership changes, and a refused move to an incomplete
destination. A gateway run must edit both repositories in one turn, show both paths
in the restore plan and restore both originals.

### 2.4.2 Repositories, not folders (G1)

A project is a git repository named by its remote (`host/owner/repo`), runnable on any machine. The
construct keeps one bare mirror per repository and is the only machine that fetches from the host,
with its own git auth, on demand and coalesced per repository. Satellites get their copy from the
mirror as git bundles over the blob lane (as builds and thread transfer carry code), and push back
the same way into a per-machine ref namespace that the construct pushes upstream. Every GitHub API
call goes through one construct-side client with conditional requests and the documented backoff.
A folder with no remote stays a local folder project on its machine. Research, decisions and plan:
[REPOS.md](REPOS.md).

### 2.5 Lanes and blobs

A lane is a second connection to the construct, opened with a single-use ticket from `lane.open`
on the control connection. After the ticket line it carries length-prefixed binary frames, relayed
to a matching lane on the satellite link, with credit-based backpressure end to end. Kinds:
`terminal` (PTY bytes and resizes), `blob` (one content-addressed file), `tail` (live command
output). The construct stores nothing for `terminal` and `tail`.

The construct keeps a content-addressed blob store (`~/.ftll/commander/blobs/<sha256>`) for
artifacts, attachments, skill files and transfer bundles. Events reference blobs by hash and never
inline them.

### 2.6 Pushing config to satellites and to OpenCode

The construct owns four kinds of config, each scoped `global`, `project` or `captain`:

| Kind | Stored as | Reaches OpenCode by |
| --- | --- | --- |
| MCP servers | rows in the construct log | `PUT /api/experimental/mcp/{server}` at runtime, no restart |
| Skills | files in the blob store | written to an FTLL-owned config dir the satellite's `opencode serve` is started with (`OPENCODE_CONFIG_DIR`), layered over the user's own |
| Agent profiles and instructions | rows | `PATCH /api/experimental/config`; per-thread context by session instruction entries (§3.3) |
| Secrets | construct secret store (OS keychain, else an encrypted file); config holds only `secret://name` | resolved at push time, sent over the encrypted link, held in the satellite's memory and the child's environment, never written to its disk or to any log |

Mechanics: the construct computes one **bundle** per satellite (the union of what its checkouts and
threads need), with a `rev` and a hash. On link-up and on every change it sends
`config.apply { rev, bundle }`; skills travel as blob hashes the satellite fetches if missing. The
satellite applies and answers `config.applied { rev }`. The Machines screen shows any machine whose
applied `rev` lags as "config drift". An offline satellite converges when it reconnects, and until
then runs on its cached bundle.

Provider accounts live on the construct and every machine gets them (user, 2026-12-10, reversing
the earlier rule that logins stay on the machine that signed in; plan and as-built notes in
[BYOK.md](BYOK.md)). The construct keeps a vault of API keys, subscription logins and
OpenAI-compatible endpoints, sealed like secrets, and pushes each machine the accounts in its scope
on link-up and after every change (`credentials.apply`, on the link the satellite dialed, never
queued). Each satellite's OpenCode holds a copy FTLL owns under ids that start with `ftll-`, and
nothing else in its store is touched. Sign-in flows still run in OpenCode on a machine; the new
login is handed up (`credential.captured`) and then given to every machine. OpenCode refreshes
tokens itself; a refreshed token goes up (`credential.rotated`) and is taken only against the
version it was refreshed from, so concurrent refreshes end on one token set. Which account is in
use is the user's choice, everywhere or per machine; a captain or swarm never switches it, and there
is no automatic rotation. A revoked satellite forgets every account.

**As built (unit C6, loadouts).** Code: `ftll-protocol/src/config.rs`, `ftll-commander/src/loadout/`
(store, resolution, sealed secrets, push) and `blobs.rs`, `ftll-satellite/src/loadout/` (applying,
the owned folder), `ftll-opencode/src/config.rs` (the file OpenCode reads, restarts),
`native/apps/cli/src/loadout.rs` and `secret.rs`. The construct and satellite modules are named `loadout`
because both crates already have a `config.rs` for their flags; the protocol module and wire names
stay `config.*`.

- **Loadouts** (after `loadout`, sazlin's and the Beaulist fork): a named bundle of items (`mcp`,
  `skill`, `agent`, `rule`, `setting`; an item's reference is `kind:name`) that may `extend` others,
  narrowed by `include` and `exclude` patterns. **Assignments** apply one globally, per project or
  per machine. A machine's set is resolved global, then project, then machine, each reference kept
  once and the closer scope winning; within a scope, loadouts apply in name order. A project
  assignment reaches every machine holding a checkout of it (the union, as above: one `opencode
  serve` serves every project on a machine). Every change is a **revision** with a snapshot of the
  config it made (`config_revisions`, never a secret's value); each machine's applied revision and
  hash are recorded, so a different hash is drift. `config.loadout_put` takes `expect` (`new`, `at
  { revision }`, `any`) so two edits can't overwrite each other unseen; every change answers a
  repeat of its request id from a receipt.
- **The MCP catalog.** Every MCP server is defined once on the construct (`config.mcp_list|get|
  put|delete`, table `config_mcp`), and loadouts reference entries by name (`mcp_ref` items, whose
  reference is `mcp:<name>`, so they override and dedupe like inline servers). Every bundle carries
  the catalog's definition in place of the reference, so satellites never see one, and changing an
  entry reaches every machine whose loadouts use it. An entry a loadout references can't be
  removed, and a loadout can't reference an entry that isn't there. `ftll loadout add … mcp` and
  `import` put definitions in the catalog and add references; `export` writes them inline so a
  folder stands on its own, and `apply-dir` catalogs them again. `ftll_commander::loadout::mcp` is
  the catalog's API inside the construct (for `ftll mcp`, unit E1); inline `mcp` items still work.
- **What OpenCode 2.4.6 does** (measured): `OPENCODE_CONFIG` names one more config file, layered
  above the user's global config and below project config, and **watched**: rewriting it by rename
  reloads skills, agents, instructions and MCP servers in the running server. `skills` (folders),
  `instructions` (files), `agents` and `mcp.servers` from every layer merge. `OPENCODE_CONFIG_DIR`
  replaces `~/.config/opencode` rather than layering, so it isn't used. Config text substitutes
  `{env:NAME}`. `GET /api/mcp` lists servers once the MCP service has started (lazily).
- **The satellite** writes `<data>/opencode/`: `opencode.json` (last), `rules/<name>.md`,
  `skills/<name>/…`, and `loadout.json`, which records every file it owns by hash. It first records
  the old and new files together, writes, removes what only the old set had, then records the new
  set, so a crash never leaves a file it wrote unowned and removing a loadout removes exactly its
  files. Approvals runs OpenCode isolated from the user's own config, on both of its servers (the
  native one and the one for projects run without their config), so loadouts are how agent config
  reaches it; the file takes the place of the empty `OPENCODE_CONFIG` file the isolation names.
  Permission rules aren't loadout items: FTLL's approvals decide every permission, and rules given
  to OpenCode could loosen them, so a loadout carrying any is refused. Skill files come from the
  construct's blob store over the link (`config.blob`, only blobs some loadout names).
- **Live or restart.** Skills, agents, rules, settings and MCP servers are live (the file reload).
  Only a **new secret value** needs a restart (of both servers), because values reach `opencode
  serve` only as its environment (`FTLL_SECRET_<NAME>`, written in the file as `{env:…}`). From the moment a restart is
  wanted, new runs wait at a gate in front of the one place runs start; when no run is going,
  `opencode serve` restarts (its supervisor swaps the start-up config) and the gate opens. If runs
  don't end within two minutes the gate opens for a while and the restart waits for the next quiet
  moment. A server whose secret the running OpenCode doesn't have yet is written `disabled` until
  it does. The answer says which (`live`, `restarted`, `restart_waiting { runs }`, `no_backend`);
  a restart that waited is reported with an uplink notice when it happens.
- **Secrets** live in the construct's [FTLL Vault](SECRETS.md#84-use). Loadout files, events and
  revisions hold names or versions. A shared MCP server gets only values allowed for the entire
  machine. A project or agent-kind restriction disables that server. A thread can request a
  scoped command environment with `ftll_secret` or `ftll_build` on a live link.
- **Push.** One task per satellite link sends `config.apply` on link-up and after every change,
  unless the machine already runs that hash; `config.sync` rewrites every file. A refused hash isn't
  sent again on the same link until something changes. An offline machine runs its cached files and
  converges when it links again.
- **Scopes:** reading loadouts, resolving and status need `read`; changing loadouts, assignments or
  secrets needs `admin`; only a construct sends `config.apply`, and only on the link its satellite
  dialed.
- **CLI.** `ftll loadout list|show|new|edit|add|rm|delete|assign|unassign|resolve|status|sync|import
  |export|apply-dir` and `ftll secret set|list|rm`, with `--json`. They link to this machine's
  construct with its local token, or to a construct this machine paired with as a client (`ftll
  join --role client`; changing config needs `admin`), over `ftll-link` directly as `ftll devices`
  does: `ftll-client`'s connection is shaped for the app (commands answered through its update
  stream, no pinned TLS for a paired device). `import` reads Claude Code, OpenCode, Codex and
  Cursor setups, shows what it found (secret-looking values hidden, as `secret:` references), and
  writes nothing until confirmed (`--yes` in scripts, `--dry-run` to only look).
- [Settings › Secrets](SECRETS.md#5-settings--secrets) creates Vault secrets with optional
  project, machine and agent limits. Access lists recent uses. Replace preserves those limits.
- **Settings** (unit U2, `ftll_protocol::settings`, `ftll-commander/src/settings/`): the
  construct keeps its settings (`settings.get|set`, table `settings_values` in its own subject,
  a revision every change, receipts by request id, `expect` refused with `Conflict`). Each
  machine's bundle carries them as `MachineSettings`, so a change wakes the same push: the
  satellite writes the harness's share into `opencode.json` (`model`; the `title` and `summary`
  agents' model; `providers.<id>.models`; `policies` with a `provider.use` deny), which OpenCode
  reloads live, and takes its own (branch prefixes, when threads settle, which OpenCode server).
  Project overrides act where FTLL starts work: `thread.create` gets the project's default model
  and is refused a provider the project turned off. MCP servers are assigned from Settings
  through loadouts named `settings`, `settings-machine-<id>` and `settings-project-<id>`
  (`settings.mcp_assign`). `provider.*` is forwarded to the machine it names and answered from
  its OpenCode; credentials never leave it. `ftll settings`, `ftll providers`.
- **Not yet:** per-location (per worktree) config
  rather than per machine; swarm and captain scopes; blob garbage collection for skills no loadout
  names.

### 2.7 Executor and the MCP catalog

The user's direction (2026-12-09): "lets have executor as a first class integration as well where we
recommend in settings/onboarding to use that and its one mcp that we sync across machines but we
can also have sort of this way to catalog and store all mcps on the machine running the construct".

[Executor](https://executor.sh) is an MCP gateway: one endpoint with six fixed tools (`skills`,
`search`, `describe`, `call`, `execute`, `resume`) in front of apps that wrap MCP servers and APIs,
holding their credentials. FTLL's recommended setup: keep MCP servers in the **catalog** on the
construct, register each with Executor, and sync only `executor` to the machines. Servers that must
run on each machine (local file tools) still go in a loadout directly.

**As built (unit E1).** Code: `ftll-protocol/src/{executor,catalog}.rs`,
`ftll-commander/src/executor/` (supervisor, tunnel proxy, app registration, settings) and
`catalog/` (store, secrets, MCP client, gateway), `ftll-satellite/src/executor.rs`, the
`executor` transport in `ftll-opencode/src/config.rs`, `native/apps/cli/src/mcp.rs`.

- **Where Executor runs.** `executor.configure` chooses: `managed` (the default), the pinned
  release (`executor@2.0.0-beta.83`) run by the construct from `<commander>/executor/` with its own
  `HOME`, data folder and key file (`keys.json`, 0600), on a port chosen once, in its own process
  group; `attach`, an Executor already running (the user's Local at `127.0.0.1:4312`, or a
  self-hosted one), opened with a construct secret; `cloud`, Executor Cloud, only when the user picks
  it (`ftll mcp executor use cloud --key-secret NAME`); `off`. Nothing is installed silently:
  `ftll mcp executor install` (asked for, or `--yes`) runs `npm install` into that folder and lets
  the launcher fetch its runtime there (478 MB on darwin-arm64). The supervisor waits for
  `/mcp/whoami` to accept the key, restarts Executor if it exits (backing off), adopts one a
  crashed construct left in the same folder, and stops it with `SIGTERM` (which it answers by
  stopping its own children) when the mode changes or the construct exits.
- **One synced server.** The built-in loadout `executor` (always listed, never stored, refused by
  `loadout_put` and `loadout_delete`) holds one item, `mcp:executor` with transport `executor`.
  Assigning it (`ftll loadout assign executor --global`) puts in each satellite's `opencode.json`
  `{"type":"remote","url":"{env:FTLL_EXECUTOR_URL}","headers":{"Authorization":"Bearer
  {env:FTLL_EXECUTOR_TOKEN}"},"codemode":false}`. The satellite binds its loopback tunnel before
  `opencode serve` starts and sets those two variables on it, so the loadout decides whether agents
  see the server and the satellite decides where it is; the token opens only the tunnel. Measured
  on 2.4.6: OpenCode substitutes `{env:…}` in the URL too, and lists `executor` as connected.
- **The tunnel.** The satellite's endpoint takes MCP's streamable HTTP (`POST`, `GET`, `DELETE`)
  and sends each request up its link as `executor.mcp` with only MCP's headers (`content-type`,
  `accept`, `mcp-session-id`, `mcp-protocol-version`, `last-event-id`) and a body of at most 1 MB.
  The construct forwards it to Executor with its credential and answers inline (up to 256 KB) or,
  for event streams and longer bodies, on a `tail` lane relayed as it arrives; a client that goes
  away resets the lane and the construct stops reading. Executor's 401/403 never reach OpenCode
  (which would look for OAuth): they become a 502 naming `ftll mcp executor status`. Requests are
  not resent after a link drop (Executor keeps no receipt of ours): the answer says the call may or
  may not have run. With no link for 2 s the endpoint says the construct is unreachable, and with
  Executor off or not installed, what to run.
- **Caller identity.** A `tools/call` carries `_meta["ai.opencode/sessionID"]`; the satellite
  resolves it to the thread as for FTLL's own tools (§3.7) and refuses sessions that are no
  thread's; the construct checks the thread is in that satellite's mirror and logs thread, machine
  and tool (`call` with its Executor path). Approval pauses (`approval-required` with an `apr_` id)
  and `resume` pass through unchanged; Executor's mode for the local API key is `model`, so the
  agent shows the request and resumes it, and that `resume` is an MCP tool call FTLL's permission
  policy (approvals #3) decides like any other. A card of its own showing Executor's prompt is a
  follow-up.
- **The catalog.** The entries are loadouts' (C6: `config.mcp_list|get|put|delete`, table
  `config_mcp`, `mcp_ref` items in loadouts, expanded into every bundle; see §2.6). E1 adds the
  Executor side as its own subject (`catalog`): `catalog.test` starts the server (or connects to it)
  on the construct with its secrets and lists its tools, `catalog.to_executor` registers it with
  Executor, and `catalog.exposed` says which entries are registered and as what (reading needs
  `read`, the others `admin`). `ftll mcp add|rm|list|show` go through `config.mcp_*`, so an entry
  added there is the same one `ftll loadout add L mcp NAME` references; `ftll mcp import` reuses
  C6's importers and keeps the MCP servers only, without touching any loadout.
- **Into Executor.** Executor's apps can't start processes, and `mcpRouter` (from `apps/mcp`) takes
  no headers, and Local Executor has no `apps.importCustom`. So `to_executor` serves the entry on
  the construct's **catalog gateway** (`http://127.0.0.1:<port>/catalog/<name>/<token>/mcp`, the
  port chosen once, the token random per entry, kept before Executor is asked because it calls the
  gateway while it registers) and deploys a generated app through Executor's own tools
  (`tools.executor.framework.release`, `tools.executor.apps.deploy`, owner `local`): a few lines over
  `mcpRouter({ url })` that ask approval for tools the server marks destructive. The gateway applies
  the entry's secrets on each request: a remote entry's request is forwarded with its headers, a
  local entry runs as one process shared by every request (ids rewritten, restarted if it exits or
  changes, stopped after 15 minutes idle). The token is a loopback capability, not the service's
  credential, which stays in the construct's sealed store. Legacy local references and brokered
  routes resolve only on satellites, so the construct refuses them for `test` and `to_executor`.
  Executor Cloud, or an Executor on another machine, can't reach the gateway, so registering asks for
  a managed or local one.
- **CLI.** `ftll mcp list|show|add|rm|test|to-executor|import` and `ftll mcp executor
  [status]|install|off|use managed|use URL [--key-secret NAME]|use cloud --key-secret NAME`, with
  `--json`; `ftll doctor` says whether Executor runs, what to run next, and whether an Executor of
  the user's own listens on 4312.
- **Evidence.** `native/crates/ftll-commander/tests/it/tools/executor.rs` (module `tools::executor` of the `it` binary: the tunnel
  against a stand-in Executor checking the bearer, streams on a lane, approvals, the built-in
  loadout's file, no key on the satellite; a stdio catalog entry with a `secret:` env tested and
  reached by the stand-in through the gateway). `native/apps/cli/tests/it/e2e_two_satellites/loadouts.rs` `executor_on_a_real_fleet` (ignored): a
  real construct with the real install of `executor@2.0.0-beta.83`, two satellites with real
  `opencode serve`.
- **Not yet:** a card of its own for Executor's approval prompts (approvals #3 is in; see above); settings and onboarding screens
  (DESIGN §11.6 specifies them); removing an entry's Executor app when the entry is removed (the
  app stays and its calls fail, since the gateway finds no entry); an `--executor` flag on `ftll
  up` (the mode is set once with `ftll mcp executor use`, and kept).

## 3. Orchestration as a first-class feature

### 3.1 The one mechanism

The user talks to one [Construct](CHIEF.md). Each project or long-running body of work has
one swarm, even when it spans repositories. The swarm’s orchestrator is its chief of staff.
Construct routes the work and follows up with that lead. The lead plans it, delegates to
workers and owns the Board. A new swarm needs a human decision. A batch is a finite set of
jobs a lead can launch. The older wire names below still use `swarm` for batches.

Every orchestrator in FTLL is the same thing: **an OpenCode thread with a role, whose durable state
lives on the construct and is reached through FTLL's MCP tools**. The thread is disposable: it can be
rotated to a fresh session or moved to another machine and loses nothing, because nothing lives in
its context that is not also in the hub.

| Orchestrator | Scope | Lives until | Origin |
| --- | --- | --- | --- |
| **Construct** | all swarms | the installation ends | [CHIEF.md](CHIEF.md) |
| **Project manager (PM)** | one swarm for a project or ongoing body of work | the hub is turned off | B3's Coordinator |
| **Captain** | one feature or area inside a project; many per project | the user demotes or deletes it | Capy |
| **Batch** | one set of like tasks | the batch finishes | FTLL, after Capy fan-out |
| **Dream worker** | one reflection run | `dream_finish` or its time cap | B3 |
| **Worker / crew thread** | one task | settled | all three |

### 3.2 Where an orchestrator's loop runs

In OpenCode, on a satellite. The construct never runs a model.

- Default host: the home satellite, if it has a checkout of the project; else the first online
  satellite that does. The user can pin a host per PM or captain (Capy's machine picker).
- A construct with no co-located satellite (`ftll construct` alone) needs one satellite marked
  **captain host**. `ftll up` is the recommended construct install for this reason.
- PM and captain threads run under an OpenCode agent profile named `ftll-captain`, pushed by config:
  read, search, web and FTLL tools allowed; edit and shell denied. They plan and delegate and cannot
  do the work inline (Capy's planner rule, enforced by permissions and not by prompt). The user can
  lift it per captain.
- Crew and worker threads use the normal profile, in a worktree, on whichever satellite placement
  picked.

### 3.3 Project hub (per project), adopted from B3

Turning the hub on for a project creates its PM thread and these stores, all on the construct:

- **Inbox and wake loop.** Things that happen become inbox events (`user_message`,
  `thread_completed`, `thread_failed`, `task_ready`, `task_completed`, `task_failed`, `task_blocked`,
  `lease_expired`, `board_mention`, `board_comment`, `timer_fired`, `artifact_published`,
  `pr_status_changed`, `webhook_received`, `dream_completed`, `cross_project_message`,
  `manual_wake`). Events coalesce for `inbox_coalesce_ms`, then wake the PM with one batch message.
  The feeders are construct-side folds over the mirror, so a thread finishing on any satellite
  wakes the PM.
- **Circuit breaker.** 50 wakes an hour by default, a tight-loop guard (5 same-source wakes in
  3 minutes → 5-minute cooldown), and a stop after 5 consecutive failed wakes. Human messages never
  count as churn. A trip raises an urgent Outbox item with a reset button.
- **Session rotation.** After 40 turns or 24 hours (configurable) the PM's OpenCode session is
  replaced by a fresh one that starts from a rotation brief: goal, charter, open tasks, crew, unread
  Outbox. Model fallback on repeated provider failure, with an Outbox alert.
- **Context injection.** Before each turn of any thread in a hub project, the satellite sets one
  session instruction entry (`PUT /api/experimental/session/{id}/instructions/entries/ftll-project`)
  with a block the construct builds, capped near 3,800 characters: goal, a preview of
  `INSTRUCTIONS.md` and `MEMORY.md`, the Board summary, the thread's role and claimed task, sibling
  workers, preferred worker models. Truncated parts name the tool call that reads the rest.
  Non-hub projects skip this entirely. Using instruction entries instead of B3's prompt prefix keeps
  the user's message clean in the transcript.
- **Memory.** Files under `~/.ftll/commander/projects/<id>/memory/`: `INSTRUCTIONS.md` (laws: signed
  by a human, read-only to dream workers), `MEMORY.md` (a lean index plus open user requests
  `R-<n>` that only the construct can close), `facts/*.md`, `topics/*.md`, `episodic/*.md`. Every
  write is a revision in SQLite with actor (`user`, `pm`, `captain`, `worker`, `dream`, `system`)
  and an `expected_revision` check; any revision can be reverted. **Habits**: agents propose a
  behavioral rule, it sits on probation, and only a human promotes it into `INSTRUCTIONS.md`.
  People can add habits to probation and edit a kept habit. An edit names the original text,
  so a stale editor cannot overwrite another change. Editing a habit never edits the rules.
  Stopping a dream keeps its saved revisions and closes the worker’s access immediately.
  The Construct remembers which worker turn to interrupt across restarts. A delayed Stop
  cannot end the next dream.
- **Board.** Tasks (`waiting`, `ready`, `claimed`, `blocked`, `completed`, `failed`, `canceled`;
  `#seq` ids, priority, labels, dependencies, leases with renewal, linked branch and PR, an in-review
  state until landed, a review-round cap of 2 with a human override) and channels with posts
  (`note`, `status`, `decision`, `handoff`, `question`, `review`), mentions and peer notices between
  workers with hop and rate limits.
  **Request changes** checks the round, request number and last update before saving a review
  post and notifying the swarm. Work in review returns to Ready. When a worker is waiting
  for a grant, it keeps the lease and gets the note. The cap stays the same in both cases.
  Each new request for another round has its own number. A delayed grant in the Inbox or
  Board cannot approve a later request for the same round.
- **Outbox.** `notify_user` at `silent`, `digest`, `attention` or `urgent`, with 2 to 6 options, one
  marked recommended, and a free-text "Other". An answer returns to the asker as an inbox event.
  Attention policy: mode (`quiet`, `balanced`, `active`), digest interval, dedupe window, **quiet
  hours** with a timezone, do-not-disturb with a pause-until, and a **catch-up brief** when the user
  comes back (completed and blocked tasks, unread Outbox, decisions, merged PRs).
- **Artifacts.** Versioned, with slug, kind (`markdown`, `html`, `json`, `code_ref`, `image`,
  `file_ref`), tags, pin, archive and restore, change notes, and comment threads anchored to a text
  range or the document. Bodies are blobs. Agents publish from a satellite by `attachment` (a blob
  put over the uplink) or inline content.
- **Dreaming.** A background run that consolidates memory. Triggers: manual, idle (`idle_minutes`
  quiet and at least `min_events` new inputs), and a nightly timer (03:00 by default). The construct
  starts a **dream worker**: a read-only thread whose only write path is the memory tools, with
  `dream_inputs` (pages of unprocessed episodic notes, tasks and artifacts, tracked by coverage) and
  `dream_finish` (summary, proposed tasks, proposed habits). It may edit `facts/`, `topics/` and
  `MEMORY.md`, never `INSTRUCTIONS.md`. A **code-drift check** flags missing paths and identifiers
  in backticked citations such as `src/auth.rs::Session`. The satellite checks whole words in the
  cited file. A match anywhere keeps the citation. Every run records its revisions and can be
  reverted as a unit. A run that hits its time cap is kept as `partial`. Dream runs refuse
  interactive prompts so they never stall.
- **Cross-project messages.** A PM can post to another project's PM (`message_project`) with a hop
  cap of 2, a dedupe key and a per-project opt-out. On one construct this is a local write, so B3's
  peer-link machinery is not needed.

### 3.4 Captains, adopted from Capy, on B3's machinery

A captain is a second kind of orchestrator thread inside a project, for work that outgrows one
thread but is narrower than the project: a feature, a triage queue, a janitor.

- **Create** from the UI (name, project, host machine, model, "crew runs on"), by **promoting** an
  existing thread (it keeps its history), or by asking a PM or another captain.
- **Crew.** Every thread a captain starts joins its crew; existing threads can be added or released.
  A thread is in at most one crew. The captain's inbox receives a crew thread's every finished turn,
  failure, question and approval request.
- **Drive.** `~/.ftll/commander/captains/<id>/`: `AGENTS.md` (the captain's own rules), `CREW.md`
  (rules injected into every crew thread on every turn, through the same instruction entry as
  project context), `NOTES.md` (plan and working notes), `skills/`, `reports/`, `handoffs/`.
  Revisioned exactly like project memory.
- **Issues are Board tasks.** A captain's work items are tasks on the project Board with
  `captain: <id>`, so the PM and other captains see them and nothing is tracked twice.
- **Crew runs on.** Per captain: `any` (placement decides), one named machine, or a set. A captain
  can name a machine for one thread.
- It shares the PM's wake loop, circuit breaker, rotation and tool set, scoped to its crew.
- **PM vs captain.** The PM is the standing manager of the project and owns memory, dreaming and
  the catch-up brief. Captains own slices and report to the Board. A project can run with a PM and
  no captains, or captains and no PM.

#### Pausing a project swarm

Pause holds a project swarm’s automatic wakes, cleanup starts and batch dispatch. It
keeps its inbox, settings and cleanup approval across restarts. A turn already running
can finish, and its result still counts. Named swarms and scheduled automations have
their own controls. Resume releases the pending work under the same limits. It cannot
clear a circuit breaker. Only a person can change the pause. The Construct checks the
revision shown on that device and remembers accepted requests for seven days.

### 3.5 Batches (`swarm.launch`)

The lead can declare a batch. The construct service distributes the items without a model.

```
swarm.launch {
  project, owner: captain | pm | user,
  items: [ { key, project?, input?, brief? } ],  // one per repo, file, ticket, or model
  brief: "<template>",
  model: one | [list]                      // a list fans each item across models
  placement: any | [machines], max_parallel, worktree: true,
  collect: none | "report" | "review"      // what happens to each result
}
```

The construct creates one Board task and one thread per item, places threads across satellites by
free capacity (running runs against a per-machine cap) and by which machines hold a checkout,
starts at most `max_parallel` at a time, retries per policy, and keeps a rollup (queued, running,
done, failed, needs you) that the UI shows as one row. When every item settles, the owner gets one
inbox event with the rollup. `collect: review` starts a reviewer thread per result using the
project's review model. This replaces T3's client-side load balancing: placement is a construct
function, used by every spawn.

#### Batches across repositories

A named swarm can own work that spans repositories. Its home project owns the batch,
the report and the single inbox event. A person with admin access can attach other
repositories at creation or later. Creation checks and saves every attachment in the
same transaction, so an unavailable target leaves no partial swarm. The home project
stays attached. The list has a revision
so one device cannot silently overwrite a newer edit. Finish or cancel an active batch
before removing a repository it uses.

Each item can name one attached project. An omitted project means home. Construct checks
every target before accepting any work. A project swarm can only target its own project.
Agents can choose among existing attachments with `ftll_swarm launch`. A launch cannot
change the list, and webhook payloads cannot choose a repository.

When any item targets another repository, each worker gets a new worktree in just its
target repository. Placement uses that repository’s checkouts, the swarm’s machine limits,
and the machine’s thread role. The target project supplies its own model, trust and setup
checks. A retry, later stage or review inherits the item’s project. The results return to
the owning swarm. A worker in another repository does not join the home project’s crew
or inherit its Drive access. Home-only launches keep their workspace choice unless a saved
layout would include another repository. In that case the worker gets one worktree in its
home repository.

### 3.6 Automations

One scheduler on the construct, merging B3's timers and T3's scheduled tasks.

- **Schedules**: `once { at }`, `interval { every }`, `fixed_time { time_of_day, weekdays, timezone }`.
  Timers persist, can be paused and resumed in place, and a timer missed while the construct was
  down fires once on start (never a burst).
- **Triggers**: thread finished or failed, task changed state, PR status changed (when the git unit
  lands), a webhook (`POST` to a per-automation path on the construct's listener, authenticated by a
  per-automation secret; reachable from this machine and nearby networks only, by the no-infrastructure rule), and a
  follow-up timer an agent sets for itself with a cancel-on-event key.
- **Actions**: wake a PM or captain with a prompt hint, start a new thread from a template (project,
  brief, model, placement), launch a swarm, or continue an existing thread.

Automations are visible and editable in the project's Automation tab and callable by orchestrators
(`schedule_timer`). They are the only timers: agents are told not to use cron or the OS.

### 3.7 FTLL's MCP tools

Every OpenCode session on every satellite gets one MCP server named `ftll`. The **satellite** hosts
it and attaches it to its own `opencode serve` (the client-hosted MCP WebSocket,
`/api/experimental/client-mcp`, which needs no listening port; a loopback HTTP server registered with
`PUT /api/experimental/mcp/ftll` is the fallback). Machine-local tools are answered by the
satellite. Hub and orchestration tools are forwarded up the link as `hub.tool_call`, and the
construct executes them.

**Identity is attached by the satellite, never taken from arguments.** The satellite knows which
session made the call and maps it to a thread, and the construct maps the thread to its role and
project. A worker reaches only its own project's hub; a PM or captain reaches its project and crew;
cross-project calls need the PM role. OpenCode names the calling session in every tool call (see
"As built" below), so the per-thread capability token once planned as a fallback isn't needed.

Tools are few, each with an `action` argument (B3's shape, which keeps the tool list short):

| Tool | Actions | Who |
| --- | --- | --- |
| `ftll_thread` | `launch`, `delegate`, `list`, `search`, `read`, `send`, `steer`, `interrupt`, `wait`, `organize`, `settle`, `move`, and the app's other thread actions (M1) | any thread for its own children; PM and captain for their scope |
| `ftll_machine` | `list`, `status`, `network`, `doctor`, … (M1; `ftll_machines` before) | any |
| `ftll_project`, `ftll_swarm`, `ftll_queue`, `ftll_automation`, `ftll_git`, `ftll_files`, `ftll_terminal`, `ftll_settings`, `ftll_account`, `ftll_loadout` | the rest of the app (M1, [MCP.md](MCP.md)) | any, within its reach and scopes |
| `ftll_swarm` | `launch`, `status`, `cancel` | PM, captain |
| `project_board` | channels, posts, tasks, leases, `notify_peer` | hub threads |
| `project_memory` | `list`, `read`, `search`, `history`, `edit`, `append`, `write`, `revert`, habits, requests, `dream_inputs`, `dream_finish` | hub threads; dream actions for the dream worker only |
| `project_artifact` | `list`, `read`, `history`, `publish`, `pin`, `archive`, `restore`, comments | hub threads |
| `project_hub` | `status`, timers, `notify_user`, `trigger_dream`, `update_config`, `list_hubs`, `message_project`, `bootstrap_project` | PM, captain; some for the user's outside agents |
| `captain_drive` | `list`, `read`, `write`, `append`, `history` | the captain and, read-only for `CREW.md` and `skills/`, its crew |
| `ask_user` | one question with options | any thread |
| `ftll_issue` | `report`, `search`, `comment`, `workaround` ([ISSUES.md](ISSUES.md)) | any thread |
| `secret` | list allowed names and scopes or run a command with a scrubbed result | any thread |
| `request_secret` | ask an admin to add a named secret to the configuration vault | any thread |

`ftll_thread launch` across machines is what T3's `delegate_task` and peer links do; here it is one
call into the construct's placement.

**As built (unit C7).** Code: `native/crates/ftll-mcp` (schemas, registry, MCP methods, the loopback
endpoint), `ftll-satellite/src/mcp.rs` (hosting, caller identity, forwarding),
`ftll-commander/src/tools/` (the tools, receipts, access rules), `ftll-opencode/src/mcp.rs`
(attaching).

- **Caller identity: OpenCode names the session.** Measured on OpenCode 2.4.6 (its bundled MCP
  client, and live calls): every `tools/call` carries `params._meta["ai.opencode/sessionID"]`, the
  calling session's id, which OpenCode sets and the model can't (the model writes only
  `arguments`). The satellite maps it to the thread owning that session, or, for a subagent's child
  session, to the thread whose transcript holds that subagent's card; any other session is refused.
  The capability-token fallback is not needed. The construct then checks that the calling thread is
  in the mirror of the satellite whose link carried the call, so a satellite can't speak for
  another machine's threads.
- **Attaching: start-up config, not the runtime routes.** Measured on 2.4.6: `PUT
  /api/experimental/mcp/{server}` and the client-hosted WebSocket (`/api/experimental/client-mcp`)
  both attach a server to one location (directory) only, and neither survives a server restart; and
  a server's tools sit behind Code Mode (one `execute` tool running JavaScript) unless it sets
  `codemode: false`. The satellite starts its own `opencode serve`, so it binds the `ftll` endpoint
  first (loopback, a free port, a random bearer token) and names it in `OPENCODE_CONFIG_CONTENT`
  (`mcp.servers.ftll`, remote, `codemode: false`, a 20-minute execution timeout), merged with any
  content already set. That applies in every location and to every restart the supervisor makes;
  OpenCode connects lazily, when a session first needs tools. Tool `t` of server `ftll` reaches the
  model as `ftll_t`: `ftll_thread`, `ftll_machine` (`ftll_machines` before M1), and `ask_user` as `ftll_ask_user`. Runtime
  attaching stays possible behind `Capabilities::custom_mcp_tools` for an OpenCode FTLL doesn't
  start.
- **The uplink.** A call goes up as `hub.tool_call` (`Uplink::ToolCall { request, caller, tool,
  arguments }`) and comes back as `Reply::ToolResult`. With no link for 2 s it fails with a retryable
  error saying the construct is unreachable, and nothing ran. A link that drops after the call went
  gets it again on the next link (within 30 s) under the same request id; the construct joins a
  resend to the attempt still running or answers it from `tool_calls`, its receipts, so the tool runs
  once. Tools that change something route their commands under ids derived from the call's
  (`<request>/create`, `<request>/brief`), so the satellites' receipts absorb a rerun after a
  construct crash too, and a launch's machine is written down before anything is sent.
- **Delivery.** An agent's routed commands (the brief, `send`) go `when_online` with a one-day ttl.
  `launch`'s create needs its machine online: with no thread made there is nothing to send the brief
  to later, so a launch to a named offline machine fails retryably; without a machine, placement
  picks an online one.
- **Scopes** (`tools/access.rs`): a thread reads (`read`, `wait`) threads of its own project and acts
  (`send`) only on threads it launched; it launches only in its own project; a thread it may not
  see gets the same answer as one that doesn't exist. A launch with no model uses the caller's.
- **`request_secret`** takes a name and a reason. An administrator can decline, enter a value
  privately, or supply a 1Password reference like `op://vault/item/field` when the construct
  finds the `op` executable on its PATH. The construct reads
  the reference once with `op read`. It saves the encrypted value and the decision together.
  Existing names cannot be overwritten here. The thread gets the outcome only. Loadouts can
  use the new name like any other configuration secret.
- **`ask_user`** writes `tool.asked` to the construct's log and waits up to ten minutes for
  `tool.answered`, then returns the question's id to wait again with. Clients list waiting
  questions with `tool.questions` and answer with `tool.answer` or through the decision queue.
  The satellite includes the calling run in the tool call. The construct uses it for crew
  status without adding a question card to the satellite transcript.
- `ftll_thread move` (H9) moves a thread as `thread.move` does and waits up to five minutes for the
  move to end. A unit adds a tool with a spec in `ftll-mcp`
  (`Registry::add`) and a handler in its own module (`ftll_commander::tools::Handler` for thread
  agents only, `tools::agent::AgentTool` for any agent; `Tools::add`); nothing matches on tool
  names centrally.

**As built (unit M1, "MCP for everything").** Code: `native/crates/ftll-mcp/src/tools/{commands,fleet,
thread,machines}.rs` and `coverage.rs`; `ftll-commander/src/tools/{agent,talk,output,fleet,
terminal,outside,thread,machines}.rs`, `server/agents.rs`; `native/apps/cli/src/agent.rs`. How to use it:
[MCP.md](MCP.md).

- **Everything the app does.** Most actions are one protocol command each: the action's other
  arguments are the command's own fields (`commands::ROWS`). The construct builds the command,
  checks it as it checks a client's (`tools::agent::allow`) and routes it under an id derived from
  the call's. Typed actions read the construct's own state (`queue list`, `swarm list`,
  `automation list`, `machine status`) or a machine's stream once (`git status` from
  `subscribe_live`, `files grep` from `subscribe_grep`), or hold a terminal's lane for a bounded
  time (`terminal open|run|read`). Left out by construction: commands carrying a secret value
  (`config.secret_set`, `tool.secret_answer`, `account.add_key`, `account.add_endpoint`, `automation.rotate_secret`),
  sign-in, changing accounts (agents list them by name and state only), pairing and trust, onboarding, the app's own view and look; any `secret`-like field in a
  reply is blanked.
- **Coverage, kept true.** `ftll_mcp::coverage` names, for every command a client may send, every
  request kind and every action in the app's registry, the tool action that does it or why agents
  don't get it. Its tests read `ftll-protocol`'s source for every command name, and `ftll-ui`'s
  test walks `keys::registry()`, so a new command or app action with neither fails the tests.
- **Who may do what.** A thread's agent reads its own project's threads, changes itself and the
  threads it launched (not delete, clear, rewind or compact itself), messages any thread it may
  read, and launches in its own project with a runtime mode no looser than its own. Admin changes
  and the user's decisions (approvals, questions, runtime modes, grants, project trust, the Inbox,
  opening an editor) are never a thread's. An outside agent is a paired device: its scopes decide,
  exactly as for the app (`auth::required` of the same command).
- **Agents talking.** `send` prefixes `[FTLL: the agent in thread "<title>" (<id>) sent this, not
  the user.]` (or `the agent <name>` for an outside agent) and a line saying how to answer and the
  hop. Hops are read from the transcript (the message that started the caller's work, or a launch's
  `tool_children.hop` for its brief), so they survive restarts; past 8 a send or launch is refused.
  At most 12 messages per sender and target in 10 minutes (`agent_messages`, counted under the
  core's lock). `restart` stops the running turn, waits for it to end in the mirror (a stopped turn
  holds the queue), then starts the message; `fresh_context` sends `thread.clear` first.
- **Waiting.** What each waiter waits for is kept per waiter and thread (`agent_waits`): the run
  its last launch or send started, the outbox request (offline machine) or composer queue entry
  (busy thread, with the run it waited behind) that will start it, and its `output_schema`. A wait
  returns that run's last message, and with a schema the JSON at its end, checked
  (`tools::output`: type, enum, const, properties, required, additionalProperties, items, lengths,
  bounds, anyOf).
- **Outside agents.** `tool.call { tool, arguments }` on a client link (protocol 38) runs a tool as
  the link's device, under the request id (namespaced per device) with receipts like any call.
  `ftll mcp serve --agent NAME` is an MCP server on stdio that sends each `tools/call` as
  `tool.call`, resending under the same id on a new link if one drops; `ftll call` and `ftll tools`
  do the same from the shell. `POST /mcp` on the construct's port (beside webhooks: this machine
  and nearby networks only; a bearer device token, plain HTTP only from loopback) serves
  the same tools. `ftll pair --agent NAME` mints the device (`read` and `operate` unless
  `--scopes`), redeems it at once and keeps its token in the keychain under `~/.ftll/agents/NAME`;
  `--remote` prints a link for `ftll join --agent` elsewhere. An outside agent's mailbox
  (`agent_mail`, `inbox read|wait`) takes threads' answers to `agent:<name>`, only from threads it
  messaged or launched; 1,000 messages and 7 days at most.

### 3.8 The decision queue (FTLL original)

The construct folds four sources into one ordered queue, served on `subscribe_fleet`:

1. Outbox items at `attention` or `urgent` from any PM or captain,
2. approval requests from any thread on any machine,
3. agent questions (`ask_user`, OpenCode's question tool) from any thread,
4. system alerts (circuit breaker tripped, machine offline with queued work, config drift).

Every decision includes the [structured card](CHIEF.md#what-every-decision-must-explain) that
explains each option, links the evidence and says why a person must choose. The morning brief
and Inbox use the same card. Incomplete authored decisions go back to the caller for correction.

Each entry names its source thread, machine, project and captain. Answering in the queue routes the
answer to wherever it was asked. The app shows the queue as a "Needs you" panel and a dock badge;
quiet hours and DND apply to notifications, never to the queue itself.

**As built (H4).** Code: `ftll-protocol/src/{queue.rs,hub/outbox.rs}`,
`ftll-commander/src/{queue.rs,hub/outbox.rs}`, `ftll-mcp/src/tools/hub.rs`, `ftll-ui/src/queue/`.

- **Where it is served.** Its own subscription, `subscribe_queue` (`StreamItem::Queue`, the whole
  queue, again on each change), not a part of `subscribe_fleet`: the fleet stays C5's, and the
  queue moves on its own signal. Commands are `queue.answer`, `queue.pause` (do-not-disturb),
  `queue.seen` (presence) and `queue.brief_dismiss`; events `queue.notice`, `queue.answered`,
  `queue.paused`. Its tables are a migration subject of their own (`queue`).
- **The app.** Inbox opens the first waiting request. With no requests it shows the catch-up
  brief, a notification hold or the empty state. Each approval starts with no selection. Select
  a scope or Deny, then confirm with the button or Return. Changing the request clears the
  selection. A standing grant covers the displayed patterns in this thread. Escape leaves the
  page. Skip for now and Later leave the request pending. Questions keep the same answers,
  attachments and selection rules as in the thread.
- **While away.** The brief links to live requests and keeps the record of completed work.
  Mark as read dismisses the brief across devices. Deliver now ends Do Not Disturb. Scheduled
  quiet hours follow Notification settings and still allow urgent notifications.
- **Folding.** Read at snapshot time from the sources, never copied: notices (`queue_notices`),
  the threads waiting on the user (an in-memory index folded from each mirrored batch, rebuilt
  from the mirrors on open), `questions`, `hubs.alert`, `outbox`, `config_machines.error`.
- **Answers.** The first claim (`queue_answers`, under the core's lock, in the transaction that
  does what it does locally) wins on every device. An approval's or the harness's answer is sent
  by the queue's driver under `queue/<entry>/<attempt>` with `when_online` delivery until its
  machine answers, so a restart or a reconnect delivers it once; a machine's refusal marks the
  attempt failed and the entry, still waiting, shows why.
- **Outbox.** `notify_user` is a `project_hub` action beside H6's timers: one tool, one handler
  (`hub::outbox::HubTool`) routing each call by its `action`; only a swarm's PM may notify. An answer is the PM's `outbox_answered` inbox event (a person's: it wakes at once and is
  never churn).
- **Attention.** Settings › Notifications (`attention.*`). The construct marks each entry
  `notify` and says when notifications are held: quiet hours hold all but urgent, do-not-disturb
  holds everything. Digest notices are gathered per interval (per minute in `active` mode).
  `queue.seen` after `attention.away_minutes`, or do-not-disturb ending, makes the catch-up brief.
- **Not yet:** Board decisions in the brief (H3), captains as askers (H7).

## 4. Binaries and packaging

### 4.1 Names

| Artifact | What |
| --- | --- |
| `ftll` | the headless CLI and daemon, both roles |
| `FTLL.app` (binary `ftll-desktop`) | the Rune GUI; `Contents/MacOS/ftll` is the embedded CLI |

`ftlld` is retired as a name. `native/apps/desktop`'s binary, currently `ftll`, becomes `ftll-desktop`.

### 4.2 CLI

```
ftll up                         construct + home satellite in one process (default install)
ftll construct [--listen lan|ADDR] [--port 7420] [--data-dir D]
ftll satellite [--data-dir D] [--name N] [--no-opencode] [--opencode-bin P]
ftll satellite --stdio          a satellite speaking the link on stdin/stdout (for SSH)

ftll pair [--role client|satellite] [--ttl 15m] [--scopes ...]   print a pairing link and QR
ftll join <ftll://link>         pair this machine as a satellite and remember the construct
ftll machines [add --ssh user@host [--no-copy] [--install] | rm ID | status]
ftll devices [approve ID | revoke ID]

ftll service install [--role up|commander|satellite] | uninstall | status | logs
ftll doctor                     opencode version, ports, link, cert, config drift
ftll export <dir> | import <dir>      construct state: log, mirror, memory, artifacts, config
ftll call TOOL '{json}' | ftll tools  every agent tool from the shell (M1; `ftll mcp serve` for MCP clients)
```

- One listener on the construct (port 7420) serves clients, satellites and lanes; `Hello.role`
  decides. A joined satellite listens on nothing.
- `ftll service install` writes a launchd agent (`~/Library/LaunchAgents/dev.ftll.<role>.plist`) on
  macOS and a systemd **user** unit on Linux (with a hint to `loginctl enable-linger`), both running
  `ftll <role>` with restart-on-failure. It installs nothing else and needs no root.
- `ftll machines add --ssh user@host` copies the `ftll` binary for the remote platform to
  `~/.ftll/bin/` if it is missing or older, then either runs the link over `ssh … ftll satellite
  --stdio`, or (`--install`) runs `ftll join` and `ftll service install` there so the satellite
  dials back on its own and survives the SSH session.

  As built (unit P2, `ftll_commander::ssh`, protocol 46):

  - **The construct does it** (`machine.ssh_add`, admin), so `ftll machines add --ssh`, the
    Machines screen's "Add over SSH" sheet and onboarding's "Add another machine" add machines
    the same way, and a machine linked over SSH stays linked after the CLI exits. An add is a
    job, one per target at a time (a second add joins it with the same copy and service options); its steps and
    outcome ride `subscribe_fleet` as `Fleet::ssh`. The CLI prints them as they end.
  - **The system `ssh`**, in batch mode with the user's config, agent and known hosts
    (`-o BatchMode=yes ConnectTimeout=10 RemoteCommand=none RequestTTY=no ServerAliveInterval=15`,
    after T3's `packages/ssh`). It never asks for a password or a host key; FTLL stores no key
    or password. Every session runs a fixed `sh -c` script with its inputs as positional
    arguments; the pairing link for `--install` goes on stdin.
  - **Copy by checksum.** One probe session says the system (`uname`), the host name, the name
    its FTLL already goes by, and the SHA-256 and version of `<data>/bin/ftll`. A different
    checksum copies the build for that system (this construct's own binary, or
    `bin/ftll-<os>-<arch>` in the construct's folder) on stdin, checked there and renamed into
    place. A newer `ftll` there is left alone and the add fails. With `--no-copy`, a missing
    or different build stops the add before linking or installing a service. The same checksum
    check applies with or without `--install`.
  - **Linked over SSH** (the default): `ssh … ftll satellite --stdio --name N`. The satellite
    registers with the construct on the other end of its stdin and stdout (`--stdio` no longer
    serves a client); the construct trusts it as the SSH user and only as `N`. The session is
    opened again with backoff (1 s doubling to 60 s) when it drops, and kept in `ssh.json` in
    the construct's folder once the machine first joined, so a restart links it again.
    `machine.ssh_remove` (`ftll machines rm N`) stops it. Its route is `ssh`.
  - **Installed** (`--install`): the construct makes a satellite pairing link, and the session
    runs `ftll join` and `ftll service install --role satellite` there (label
    `dev.ftll.satellite`, or `dev.ftll.satellite.<hash>` for a data folder other than `~/.ftll`,
    so it never replaces the machine's main one). The machine dials back as a paired device.
  - **Clear failures** (`SshProblem`): unreachable (unknown name, refused, no answer), login
    refused, unknown or changed host key, an unsupported system, no build for that system, a
    newer `ftll` there, a name another machine of the fleet has, and never joining; each with
    what to do and what `ssh` said.
  - **Agents** can't add or unlink machines: like pairing, it is a person's trust decision
    (`ftll_mcp::coverage`).
  - An SSH link doesn't need the construct reachable at all, since the construct dials out.
- The app's first run: connect to `127.0.0.1:7420`; if nothing answers, start the embedded
  `ftll up` detached (as it starts `ftlld` today). "Connect to a construct…" takes a pairing link
  instead, and the app then runs nothing locally.
- OpenCode is still found on `PATH` (bundling a pinned build stays in the existing plan, M2).

### 4.3 Toward a hosted construct

The hosted product is `ftll construct` run by us for a customer: same binary, same listener, same
protocol. It differs in three places, all outside this design's shape: an account and tenancy layer
in front of the listener, a real certificate, and blob and SQLite storage we back up. Satellites
already dial out, so customers' machines join a hosted construct as they join a self-hosted one.
A hosted construct has no home satellite, which the "captain host" rule in §3.2 already covers.

## 5. Crate layout and migration

### 5.1 Target layout

```text
native/apps/cli               ftll: argument parsing, service install, doctor. Thin.          (new)
native/apps/desktop           ftll-desktop / FTLL.app. Thin Rune host.                        (bin renamed)
native/crates/ftll-protocol   the contract; new modules in §2.1
native/crates/ftll-link       transports (memory, TCP, TLS, stdio), framing, symmetric RPC,
                       reconnect, pairing handshake, lanes                             (new)
native/crates/ftll-store      the event log, receipts, per-subject migrations, and the thread
                       projections both roles fold                                     (new, from apps/daemon/src/store)
native/crates/ftll-satellite  today's daemon as a library: server, orchestrator, projects,
                       threads, backends; plus uplink, config apply, MCP host          (moved from apps/daemon/src)
native/crates/ftll-commander  registry, auth, mirror, router, placement, config, scheduler,
                       hub/{inbox,board,memory,artifact,outbox,dream}, captain, swarm   (new)
native/crates/ftll-mcp        the FTLL MCP server and tool schemas                            (new)
native/crates/ftll-backend    unchanged
native/crates/ftll-opencode   + runtime MCP, instruction entries, config patch, session
                       export/import, agent profiles
native/crates/ftll-client     one connection to a construct; unchanged API, + fleet and hub
                       topics and lanes
native/crates/ftll-ui         + machines/, hub/, captains/, queue/, settings/config
native/crates/ftll-testkit    dev-only: Fleet (a construct and N satellites), scripted backend (new, from apps/daemon/tests/common)
```

Dependencies still point down: hosts → `ftll-ui` → `ftll-client` → `ftll-link` → `ftll-protocol`;
`native/apps/cli` → `ftll-commander`, `ftll-satellite` → `ftll-store`, `ftll-link`; `ftll-satellite` →
`ftll-mcp`, backends. `ftll-commander` never depends on a backend, which is how "the construct never
runs a model" is enforced by the build. `ftll-ui` never depends on either role.

Migrations stop being one shared array: `ftll-store` tracks a version per subject
(`schema_versions(subject, version)`), so two units adding tables do not conflict.

AGENTS.md rule changes: "ask `ftlld`" becomes "ask the construct through the protocol"; add "the
construct never depends on a backend crate" and "a hub or captain tool resolves its caller from the
link, never from arguments".

### 5.2 Keeping the four in-flight units mergeable

What they touch: transcript, approvals and sidebar touch `ftll-protocol`, `ftll-opencode` and
`ftll-ui`. Only composer touches `apps/daemon` (`store/composer.rs`, `store/mod.rs`,
`migrations.rs`, `threads.rs`, tests).

1. **Land all four first**, in the order composer → approvals → transcript → sidebar (composer has
   the only daemon changes; the other three then conflict only in `model.rs`, `command.rs`,
   `event.rs`, `mapper.rs` and `ftll-ui/src/app`, which the coordinator resolves once).
2. **Then unit C1 does the move**, as `git mv` with no edits in the same commit:
   `apps/daemon/src` → `native/crates/ftll-satellite/src`, `apps/daemon/tests` → `native/crates/ftll-satellite/tests`.
   Renames are tracked, so a late fix on an old branch still rebases.
3. **Nothing the UI depends on changes meaning.** The construct speaks the machine protocol upward
   and routes it, new fields are defaulted, so `ftll-client::Store`, every scene and every headless
   UI test pass unchanged against a construct. The acceptance test for C4 is exactly that: the
   existing UI test suite and `e2e-first-session` green through `ftll up`.
4. Construct work before C1 lands may only add new files (`ftll-link`, new protocol modules).
5. If one of the four slips, it rebases over the move; the rename-only commit makes that mechanical.
   Do not hold C1 for more than one straggler.

Thread organization commands from the sidebar unit (rename, archive, pin and so on) stay where they
were implemented, on the owning satellite, routed by the construct with `when_online` delivery. They
are not moved to the construct.

## 6. Feature inventory for docs/PARITY.md

Append under a new heading "Construct, project hub and captains". Same columns as the existing table.
Source shorthand: `H/` `apps/server/src/projectHub/`, `HM/` `apps/server/src/mcp/toolkits/projectHub/`,
`HW/` `apps/web/src/components/projectHub/`, `HC` `packages/contracts/src/projectHub.ts`,
`HS/` `scripts/projectHub/`, `HU/` `docs/user/` (all in the B3 repo); `Capy:` is
`docs.capy.ai/captains`; `FTLL` is this document.

Existing rows to edit: "Peer links: server-to-server delegation" → `out`, superseded by the construct
(`ftll_thread` across machines). "Load balancing new threads across machines" → covered by
"Placement" below. "Desktop-managed SSH", "LAN pairing", "Pairing auth" → keep,
evidence will point at units C3 and P2. "Scheduled tasks" → covered by "Automations" below.

| Area | Feature | Priority | Status | FTLL evidence | Source |
| --- | --- | --- | --- | --- | --- |
| Construct | Construct and satellite roles in one `ftll` binary; `ftll up` runs both | CORE | todo |  | FTLL §1 |
| Construct | Machine registry with live status, load and config drift | CORE | todo |  | FTLL §2.3 |
| Construct | Satellites dial out; link over memory, TCP+TLS, SSH stdio | CORE | todo |  | FTLL §2.1 |
| Construct | Pairing links and QR, device tokens, scopes, approval, revocation | CORE | todo |  | FTLL §2.2; T3 `docs/internals/04_environment-auth.md` |
| Construct | Mirror of every satellite's thread log; threads readable while a machine is offline | CORE | todo |  | FTLL §1.3 |
| Construct | Routed commands with `now` / `when_online` delivery and a per-machine outbox | CORE | todo |  | FTLL §2.3 |
| Construct | Logical projects with checkouts on several machines | CORE | todo |  | FTLL §1.2 |
| Construct | Placement: pick a machine for a new thread by capacity and checkout | IMP | todo |  | FTLL §3.5; T3 `packages/client-runtime/src/load-balancing.ts` |
| Construct | Lanes: relayed terminal, blob and tail streams with backpressure | CORE | todo |  | FTLL §2.5 |
| Construct | Thread transfer between satellites (git bundle, session export, handoff brief) | IMP | todo |  | FTLL §2.4; T3 `WC/chat/ThreadHandoffDialog.tsx` |
| Construct | Central MCP config pushed to every satellite's OpenCode | CORE | todo |  | FTLL §2.6 |
| Construct | Central skills pushed to satellites | CORE | todo |  | FTLL §2.6 |
| Construct | Secret store with `secret://` references, resolved at push | IMP | todo |  | FTLL §2.6; T3 `U/secrets.md` |
| Construct | Agent profiles (`ftll-captain` read-only planner) pushed as OpenCode agents | IMP | todo |  | FTLL §3.2 |
| Construct | Decision queue: Outbox, approvals, questions and alerts from every machine | CORE | todo |  | FTLL §3.8 |
| Construct | `ftll service install` (launchd, systemd user unit) | IMP | todo |  | B3 `docs/operations/06_devbox-project-hub.md`; T3 `S/cli/service.ts` |
| Construct | `ftll machines add --ssh` (push binary, join, install service) | IMP | todo |  | T3 `D/ssh`, `packages/ssh` |
| Construct | `ftll doctor` | NICE | todo |  | T3 `S/cli/doctor.ts` |
| Construct | Export and import of construct state; move a construct without two running | IMP | todo |  | `H/ProjectHubTransferService.ts`, B3 `docs/operations/06_devbox-project-hub.md` |
| Construct | Tailscale `whois` auto-approval of tailnet peers | — | out | user: no Tailscale dependency; iroh instead (T1) | FTLL §2.2 |
| Construct | Direct app-to-satellite lanes | NICE | todo | protocol leaves `route` for it | FTLL §1.5 |
| Construct | Hosted construct (accounts, tenancy) | — | out | out: self-hosted first; §4.3 keeps it possible | FTLL §4.3 |
| Construct | Several constructs federated | — | out | out: one construct per fleet | `HU/project-hub-federation.md` |
| MCP tools | `ftll` MCP server on every session, caller identity from the link | CORE | todo |  | FTLL §3.7; `HM/handlers.ts` (`resolveCallerProject`) |
| MCP tools | `ftll_thread`: launch, list, read, send, steer, interrupt, wait across machines | CORE | todo |  | T3 `S/mcp/OrchestratorMcpService.ts`; FTLL §3.7 |
| MCP tools | `ask_user` | CORE | todo |  | T3 `user_input_request` |
| MCP tools | Outside agents: the construct's `/mcp` for the user's other agents, nearby networks only | NICE | todo |  | T3 `S/mcp/McpHttpServer.ts`; B3 changelog `.14` "Cloud MCP Hub setup" |
| Project hub | Enable, open and cleanly turn off a hub per project; entry points in sidebar, palette, settings | CORE | todo |  | `H/ProjectHubService.ts`, `HW/ProjectHubPage.tsx`; changelog `.21`, `.14` |
| Project hub | Project manager thread with model picker | CORE | todo |  | `H/ProjectHubRuntime.ts`; changelog `.14` |
| Project hub | Event inbox, coalescing and the wake loop | CORE | todo |  | `H/ProjectInboxService.ts`, `H/ProjectHubEventFeeders.ts` |
| Project hub | Circuit breaker (hourly budget, tight loop, consecutive failures) with reset | CORE | todo |  | `H/ProjectCircuitBreakerService.ts` |
| Project hub | Session rotation with a brief, model fallback and failure alert | IMP | todo |  | `H/ProjectCoordinatorRotationService.ts` |
| Project hub | Per-turn project context injection, capped, zero cost for non-hub projects | CORE | todo |  | `H/ProjectContextBuilder.ts`; changelog `.26` |
| Project hub | Delegation charter: Board first, workers in worktrees | IMP | todo |  | changelog `.26` |
| Project hub | Worker model preferences (implementation, review) applied to delegations | IMP | todo |  | `HC` `ProjectHubWorkerModelPreferences`; changelog `.24` |
| Project hub | Overview tab: metrics, active threads, workers, Outbox on top | CORE | todo |  | `HW/ProjectHubOverviewTab.tsx` |
| Project hub | Threads tab: Waiting on you, Working, Idle, Reminder set, Settled | IMP | todo |  | `HW/ProjectHubThreadsTab.tsx`; changelog `.25` |
| Project hub | PM thread view filter (All activity / For me), folded inbox cards | IMP | todo |  | `HW/CoordinatorThreadViewToggle.tsx`; changelog `.24` |
| Project hub | Hubs section in the sidebar, user-ordered, with status and unread counts | IMP | todo |  | changelog `.13`, `.25` |
| Project hub | Resizable hub split panes; PM chat beside the hub | IMP | todo |  | `HW/ProjectHubEmbeddedThread.tsx`; changelog `.13` |
| Project hub | Custom project icon and quick rename in hub views | NICE | todo |  | `HW/ProjectHubIdentityPopover.tsx`; changelog `.16` |
| Project hub | Several projects on one repository | NICE | todo |  | changelog `.14` |
| Project hub | Bootstrap a hub in one call (goal, instructions, memory, artifacts, tasks), idempotent | IMP | todo |  | `HM/tools.ts` `bootstrap_project`; `HU/project-hub-federation.md` |
| Project hub | Self-project bootstrap from a thread | NICE | todo |  | changelog `.21` |
| Project hub | Cross-project PM messages with hop cap, dedupe and opt-out; `list_hubs` | IMP | todo | local on one construct | `HU/project-hub-federation.md`, `H/projectHubPeers.ts` |
| Project hub | Usage tagged by role (PM, dream, worker, delegate) | NICE | todo |  | changelog `.23` |
| Memory | Memory files with revisions, actors, `expected_revision`, revert | CORE | todo |  | `H/ProjectMemoryService.ts` |
| Memory | Facts vs laws: `INSTRUCTIONS.md` human-signed, `facts/`, `topics/`, `episodic/` | CORE | todo |  | `H/ProjectMemoryService.ts`; changelog `.16` |
| Memory | Provisional habits: propose, probation, keep, dismiss, promote, prune stale | IMP | todo |  | `HC` `ProjectProvisionalHabit`; changelog `.16` |
| Memory | Open user requests `R-n` that only the construct closes or reopens | IMP | todo |  | `H/ProjectMemoryRequests.ts` |
| Memory | Memory search and paged reads | CORE | todo |  | `HM/tools.ts` `project_memory` |
| Memory | Memory tab: rendered Markdown, history, revert | CORE | todo |  | `HW/ProjectHubMemoryTab.tsx` |
| Memory | Disk safety: path, symlink and size limits on memory files | IMP | todo |  | `H/ProjectMemoryDiskSafety.test.ts` |
| Dreaming | Dream runs as a dedicated read-only worker with revision-checked tools | CORE | todo |  | `H/ProjectDreamService.ts`; changelog `.14`, `.16` |
| Dreaming | Triggers: manual, idle, nightly at a set time | CORE | todo |  | `HC` `ProjectDreamTrigger`, `ProjectHubDreamConfig` |
| Dreaming | `dream_inputs` coverage and `dream_finish` with proposed tasks and habits | CORE | todo |  | `HM/tools.ts`; `H/ProjectHubDb.ts` `hub_dream_coverage` |
| Dreaming | Dream run list, per-run revisions, revert a run; `partial` on time cap | IMP | todo |  | `HC` `ProjectDreamRun`; changelog `.15` |
| Dreaming | Code-drift check on memory citations | NICE | todo |  | `H/ProjectDreamCodeDrift.ts` |
| Board | Tasks: statuses, `#seq`, priority, labels, dependencies, unblocking | CORE | todo |  | `H/ProjectBoardService.ts` |
| Board | Leases: claim, renew, release, expiry event | CORE | todo |  | `HM/tools.ts` `project_board` |
| Board | In-review state until landed; linked branch, head SHA, PR | IMP | todo |  | `HC` `ProjectBoardTaskReview`; changelog `.13`, `.14` |
| Board | Review-round cap with a human-only grant | IMP | todo |  | `H/projectReviewCap.ts`; changelog `.22` |
| Board | Channels and posts (note, status, decision, handoff, question, review), mentions | IMP | todo |  | `H/ProjectBoardService.ts` |
| Board | Peer notices between workers with hop and rate limits | NICE | todo |  | `H/projectHubPeers.ts` |
| Board | Board tab: Tasks and Posts views, faceted label filter, sort, pagination | CORE | todo |  | `HW/ProjectHubBoardTab.tsx`; changelog `.14`, `.16` |
| Board | Board grooming: stale, duplicate-label and reprioritize suggestions | NICE | todo |  | `H/ProjectBoardGrooming.ts`, `HW/ProjectHubBoardGroomingDialog.tsx` |
| Outbox | `notify_user` at four levels, with dedupe | CORE | todo |  | `H/ProjectOutboxService.ts` |
| Outbox | Questions with 2 to 6 options, a recommended one, free-text Other | CORE | todo |  | `HW/OutboxQuestion.tsx`; changelog `.9`, `.14` |
| Outbox | Answers return to the asker; cleared on every device | CORE | todo |  | `H/ProjectOutboxService.ts`; changelog `.9` |
| Outbox | Attention policy: mode, digest interval, dedupe window | IMP | todo |  | `HC` `ProjectHubAttentionPolicy` |
| Outbox | Quiet hours with timezone; do-not-disturb with pause-until | IMP | todo |  | `HC` `ProjectHubQuietHours` |
| Outbox | Catch-up brief on return | IMP | todo |  | `HC` `ProjectHubCatchUpBrief` |
| Outbox | Desktop notifications and dock badge for attention and urgent | CORE | todo |  | changelog `.9` |
| Outbox | Push-button answers from mobile push | — | out | out: no mobile app and no push relay. Equivalent: desktop notification actions; optional user-supplied webhook (ntfy and the like), NICE | `H/CoordinatorAwarenessPublisher.ts`; changelog `.13` |
| Outbox | Live PM activity across linked devices over the relay | — | out | out: hosted relay. Covered by the construct's shell stream to every paired device | changelog `.11` |
| Artifacts | Versioned artifacts: publish, history, pin, archive, restore, tags | CORE | todo |  | `H/ProjectArtifactService.ts` |
| Artifacts | Kinds: markdown, json, image, code_ref, file_ref rendered natively | CORE | todo |  | `HC` `ProjectArtifactKind` |
| Artifacts | Publish from an agent by upload or inline | CORE | todo |  | `HM/tools.ts` `project_artifact` |
| Artifacts | Comments anchored to a text range or the document; reply, resolve | IMP | todo |  | `HW/ArtifactMarkdownAnnotator.tsx`, `HW/ArtifactCommentRail.tsx` |
| Artifacts | Artifacts tab with expanded review view | CORE | todo |  | `HW/ProjectHubArtifactsTab.tsx`; changelog `.20` |
| Artifacts | HTML artifacts: open in the system browser from a signed construct URL | IMP | todo | no inline render: no webviews | `H/ProjectArtifactBrowserPreview.ts`; changelog `.20` |
| Artifacts | Interactive HTML "Artifact Studio" inline, with live data | — | out | out: needs a webview. HTML opens in the browser instead | `HW/ArtifactStudioFrame.tsx` |
| Artifacts | Public and email-invited share links on hosted pages | — | out | out: hosted (`app.b3hub.dev`, `sandbox.b3tunnels.dev`). Equivalent below | `H/ProjectArtifactShareService.ts`, `HU/shareable-artifacts.md` |
| Artifacts | LAN share link served by the construct, read-only, revocable, secret scan before sharing | NICE | todo | the self-hosted equivalent | FTLL; `HU/shareable-artifacts.md` |
| Artifacts | External comments synced from shared pages | — | out | out: depends on hosted shares | `H/ProjectArtifactShareSyncService.ts` |
| Automations | Timers: once, interval, fixed time with weekdays and timezone | CORE | todo |  | `H/ProjectTimerService.ts`, `HC` `ProjectHubTimerSchedule` |
| Automations | Follow-up timers set by agents, cancel-on-event | IMP | todo |  | `HM/tools.ts` `schedule_timer` |
| Automations | Pause, resume in place, edit; missed timers fire once | IMP | todo |  | changelog `.14`, `.13` |
| Automations | Triggers: thread and task events, PR status, webhook | IMP | todo |  | `H/ProjectHubEventFeeders.ts`; T3 `S/scheduledTasks` |
| Automations | Actions: wake an orchestrator, start a thread from a template, launch a swarm | CORE | todo |  | FTLL §3.6; `Capy:` "Automations and the API" |
| Automations | Automation tab with a schedule editor | IMP | todo |  | `HW/ProjectHubAutomationTab.tsx`; changelog `.22` |
| Automations | Durable multi-stage workflows in code | NICE | todo | Rust-native design to be done; not TypeScript | `H/ProjectHubWorkflowBridge.ts`, `skills/t3-workflows` |
| Captains | Create a captain: name, project, host, model, access | CORE | todo |  | `Capy:` "Create a Captain" |
| Captains | Promote a thread to a captain; demote, archive, delete | IMP | todo |  | `Capy:` "Create", "Demote or delete" |
| Captains | Crew: threads a captain starts join; add, release, move between crews | CORE | todo |  | `Capy:` "Manage the crew" |
| Captains | Captain hears every crew turn end, failure and request | CORE | todo |  | `Capy:` intro |
| Captains | Drive: `AGENTS.md`, `CREW.md`, `NOTES.md`, `skills/`, `reports/`, revisioned | CORE | todo |  | `Capy:` "Captain Drive" |
| Captains | `CREW.md` injected into every crew thread each turn | CORE | todo |  | `Capy:` "Captain Drive" |
| Captains | Issues tracked as Board tasks assigned to crew threads | CORE | todo |  | `Capy:` "Follow the work" |
| Captains | "Crew runs on": any, one machine or a set; per-thread override | CORE | todo |  | `Capy:` "Projects and machines" |
| Captains | Captain view: overview, in-progress issues, crew beside the chat, drive | CORE | todo |  | `Capy:` "Follow the work" |
| Captains | Read-only planner profile for PMs and captains | IMP | todo |  | Capy blog "Captain vs Build" |
| Captains | Captains read and message each other | NICE | todo |  | `Capy:` "Good to know" |
| Captains | Filter PRs by captain | NICE | todo | needs the PR unit | `Capy:` "Manage the crew" |
| Captains | Org sharing, owners and private captains | — | out | out: single user, no accounts | `Capy:` "Share a Captain" |
| Captains | Cloud machines for captains and crew | — | out | out: no cloud. Satellites are the user's machines | `Capy:` "Projects and machines" |
| Swarms | `swarm.launch`: items × brief × models, `max_parallel`, placement, retries | CORE | todo |  | FTLL §3.5 |
| Swarms | Rollup row and view; one inbox event when the batch settles | CORE | todo |  | FTLL §3.5 |
| Swarms | `collect: review` starts a reviewer per result | NICE | todo |  | FTLL §3.5 |
| Integrations | Slack bridge over B3's relay with one-click OAuth | — | out | out: hosted relay | `H/slack/SlackRelayTransport.test.ts`; changelog `.31` |
| Integrations | Slack bridge over Socket Mode with the user's own Slack app: mention a PM, bound threads, Outbox buttons, home alerts | NICE | todo | self-hostable: the construct dials Slack outbound; no FTLL infrastructure | `H/slack/*`, `HU/project-hub-slack.md` |
| Integrations | B3 Connect relay and tunnels | — | out | out: hosted. iroh with the construct's own relay, SSH instead | changelog `.28` |
| Integrations | Hosted web app | — | out | out: native only | changelog `.13` |
| Integrations | Product analytics and automatic agent feedback | — | out | out: no telemetry service | changelog `.16`, `.21` |
| Fork upkeep | Upstream scout, merge train, brand overlay, workflow lockdown, i18n merge, TestFlight and devbox release scripts | — | out | out: B3's own fork maintenance, not product | `HS/*` |
| Fork upkeep | DevOps loops and the upstream-sync watchdog | — | out | out: specific to maintaining a fork. Automations cover the general case | `H/ProjectHubDevOpsLoops.ts` |

## 7. Unit plan

Each unit is about a day for one strong agent, owns the listed modules and nothing else, and is done
only when its evidence passes and the PARITY rows it finishes are marked `done` with that evidence.
Every unit also runs `cargo fmt --all`, `cargo lint`, `cargo test --workspace`.

### 7.1 How everything is verified end to end on one Mac

- **`ftll-testkit::Fleet`** (built in C1, grown in C2 and C4): starts a construct and N satellites,
  either in one process over memory links (fast, for most tests) or as **separate `ftll` child
  processes with separate `--data-dir`s, `--name`s and port 0** (for anything about links, restarts
  and pairing). It exposes `fleet.client()`, `fleet.satellite(i).kill()`, `.restart()`,
  `.partition()` (drops the link without killing the process) and `.backend()`.
- **Scripted backend** (exists in `apps/daemon/tests/common`): deterministic items, deltas,
  approvals and tool calls, including scripted MCP calls into `ftll-mcp`. Used for all logic tests.
- **Real model**: `scripts/e2e/*.sh` run the same flows against real `opencode serve` processes, one
  per satellite, on `opencode/big-pickle`, which needs no credentials. Marked `#[ignore]` in cargo
  and run by the script, as `e2e-first-session.sh` is today. Briefs for big-pickle are exact ("Call
  the tool `ftll_thread` with action `launch` and brief `Reply with exactly: pong`") so results are
  assertable.
- **UI**: three layers, all required for a UI unit. Headless `rune::Runtime` tests that fold fleet
  and hub updates and drive clicks and keys; `--snap` scenes for every new screen and state
  (checked in under `native/crates/ftll-ui/snaps/`); and one `--realtime --script` run of the real
  `ftll-desktop` against a child-process Fleet, asserting on the app's accessibility tree and a
  final snapshot.
- **Two satellites on one Mac** differ by data dir and name only. Each has its own `opencode serve`
  on its own port with its own password, which the spine already does per process.

### 7.2 Units

**Wave 0: land what is in flight** (coordinator, not a unit): merge composer, approvals,
transcript, sidebar per §5.2.

**C1: Role split and the `ftll` CLI.** Depends: wave 0.
Scope: `git mv` the daemon into `native/crates/ftll-satellite`; extract `native/crates/ftll-store` (log, receipts,
per-subject migrations, thread projections); new `native/apps/cli` with `ftll satellite` and a temporary
`ftll up` that runs only the satellite on 7420; rename the desktop binary and its launcher logic;
move test helpers into `native/crates/ftll-testkit`. No behavior change.
Owns: `native/apps/cli`, `native/crates/ftll-satellite` (move), `native/crates/ftll-store`, `native/crates/ftll-testkit`.
Evidence: every existing test passes at its new path; `scripts/e2e-first-session.sh` passes through
`ftll up`; `ftll-desktop --snap` scenes are byte-identical to before.

**C2: Links.** Depends: C1.
Scope: `native/crates/ftll-link`: `Transport` (memory, TCP, stdio), symmetric request/reply framing,
`Hello.role`, reconnect with backoff, lanes (ticket, binary frames, credits). Protocol v3 `link` and
`lane` modules. `ftll-client` and the satellite server move onto it.
Owns: `native/crates/ftll-link`, `ftll-protocol/src/{link,lane}.rs`, `ftll-client/src/connection.rs`.
Evidence: property test of framing over all three transports; a 500 MB blob lane runs while a chat
stream on the control link keeps p99 delta latency under 5 ms; existing reconnect tests pass on
`ftll-link`.

**C3: Trust.** Depends: C2. Parallel with C4.
Scope: TLS with a pinned self-signed certificate, pairing links and QR, device tokens (hashed),
scopes, pending approval with the comparison phrase, revocation that drops live links;
`ftll pair`, `ftll join`, `ftll devices`; keychain storage.
Owns: `ftll-link/src/{tls,pairing}.rs`, `ftll-commander/src/auth.rs`, `ftll-protocol/src/machine.rs`
(device part), CLI subcommands.
Evidence: child-process Fleet test: join with a code succeeds; reused, expired and wrong-fingerprint
codes fail; a `read` client is refused `message.send`; revoking a satellite closes its link within
1 s and its next connect is refused; a packet capture of the LAN link shows no plaintext token.

**C4: Construct core.** Depends: C2. Two units, in order.
*C4a: registry and mirror.* `native/crates/ftll-commander` with its own log; machine registry and status;
`subscribe_log` on the satellite; the mirror and its projections; serving `subscribe_thread` from
the mirror with `ThreadSnapshot.log`; re-emitting shell events. Adds the wrapping `Command`/`Event`
variants per subject.
*C4b: routing and placement.* Logical projects and checkouts; `thread.create` with a machine or
placement; routing of every machine command; `delivery: now | when_online` and the per-machine
outbox; `ErrorCode::Unreachable`; real `ftll up` (both roles over a memory link) and
`ftll construct`.
Owns: `native/crates/ftll-commander/src/{registry,mirror,router,placement,directory}.rs`,
`ftll-protocol/src/placement.rs`, `ftll-satellite/src/uplink.rs`.
Evidence: (a) Fleet of one construct and two satellites: a thread created on satellite 2 through the
construct streams to the client; kill satellite 2 mid-run and restart it: the mirror ends
event-for-event equal to the satellite's log, the client saw no duplicate and no gap. (b) With
satellite 2 down, the thread is still readable, a `now` send fails `Unreachable`, a `when_online`
send is delivered exactly once after restart. (c) The whole existing `ftll-ui` test suite and
`e2e-first-session` pass through a construct unchanged. (d) `scripts/e2e/two-satellites.sh` with
big-pickle on both. (e) Added delta latency through the construct measured and under 2 ms on
loopback.

**C5: Fleet UI.** Depends: C3, C4b.
Scope: Machines screen (status, load, drift, pair with QR, approve, revoke, rename), machine picker
on a new thread, machine badge and offline state on threads, "send when it's back" and "move"
prompts, "Connect to a construct…" on first run.
Owns: `ftll-ui/src/machines/`, `ftll-client` fleet topic.
Evidence: Runtime tests for each action; snaps for online, offline, pending-approval and drift;
`--realtime --script` against a child-process Fleet: pair a third satellite from the UI by pasting
its link, start a thread on it, see the reply.

As built (C5):

- **The fleet stream.** `subscribe_fleet` (scope `read`) sends the whole `Fleet` when it starts
  and again whenever it differs: a fleet is a handful of machines, so there is no cursor and a
  resubscribe starts with the current one. It wakes on a link coming or going, a heartbeat, a
  device or name changing, and every 3 s for what moves silently (routes, drift). Devices ride it
  only for an `admin` client.
- **Load history and backend health** live in the construct's memory (`fleet.rs`): the most runs
  going in each 150 s step of the last hour, and the backend's version and whether it answered,
  which the satellite sends with each heartbeat (`machine.backend`, `Backend::version`). A
  construct that restarts starts its meters over.
- **Rename** is `machine.rename` (scope `admin`), a `machine.renamed` event in the construct's
  log; the machine keeps its id and the name it links under.
- **The new-thread picker** asks only when a project has checkouts on more than one machine.
- **Offline threads**: while the fleet shows a thread's machine offline, the app sends with
  `when_online` from the start instead of failing first; Move is drawn disabled until H9.
- **Connect to a construct** pairs as a `client` from a link with a code (TLS pinned to the
  fingerprint, or iroh by key with a fresh key of the app's own), keeps the token in the keychain
  and the record in `~/.ftll/client/commander.json`. A link with no code is refused with how to get
  one: asking to be approved stays `ftll join`'s.
- **Evidence**: `scripts/e2e/machines-ui.sh` runs `ftll-desktop --realtime --script` against a
  child-process fleet on the scripted backend.

**C6: Config push.** Depends: C4b. Parallel with C5, C7, H1.
Scope: MCP servers, skills, agent profiles and secrets on the construct; bundles with `rev`;
`config.apply`/`config.applied`; the satellite applies to OpenCode (runtime MCP, config patch,
FTLL-owned config dir); the construct's content-addressed blob store (skills travel as blobs);
drift; settings UI for MCP servers, skills and secrets.
Owns: `ftll-commander/src/config/`, `ftll-commander/src/blobs.rs`, `ftll-satellite/src/config.rs`, `ftll-opencode/src/config.rs`,
`ftll-protocol/src/config.rs`, `ftll-ui/src/settings/config/`.
Evidence: add an MCP server in the UI → `GET /api/mcp` on both satellites' OpenCode lists it with no
restart; add a skill → `/api/skill` lists it and a big-pickle thread activates it; a secret used by
an MCP server's env never appears in any SQLite file or log under either data dir (grep in the
test); a satellite that was offline converges on reconnect and shows drift until then.

**C7: FTLL MCP server and thread tools.** Depends: C4b. Parallel with C5, C6, H1.
Scope: `native/crates/ftll-mcp`; hosting on the satellite and attaching to OpenCode; **resolve caller
identity first** (§3.7) and write down which mechanism was used; `hub.tool_call` uplink; tools
`ftll_thread`, `ftll_machines`, `ask_user`; a registry other units add tools to.
Owns: `native/crates/ftll-mcp`, `ftll-satellite/src/mcp.rs`, `ftll-commander/src/tools/`.
Evidence: scripted backend: a thread on satellite 1 launches a child on satellite 2, waits, reads
its transcript; a forged `thread` argument cannot read another project's thread.
`scripts/e2e/delegate.sh`: big-pickle on satellite 1 is told to launch a thread with brief "Reply
with exactly: pong"; a thread appears on satellite 2 whose last assistant message is `pong`.

**P1: Service and app packaging.** Depends: C4b. Parallel with wave C5–C7.
Scope: `ftll service install|uninstall|status|logs` for launchd and systemd user units;
`FTLL.app` bundle with the embedded `ftll` and first-run start; `ftll doctor`.
Owns: `native/apps/cli/src/{service,doctor}.rs`, `native/apps/desktop` bundle script.
Evidence: on this Mac, install the `up` service into a throwaway label and data dir, `launchctl`
shows it running, kill -9 it and it returns, uninstall removes the plist; generated systemd unit
checked with `systemd-analyze verify` in a Linux container; the bundled app starts its embedded
`ftll up` on a clean data dir.

> **Milestone A: multi-machine FTLL.** After C1–C7 and P1: one app, a commander, any number of
> machines, central MCP and skills, agents that start threads on other machines.

**H1: Hub core.** Depends: C4b (tools need C7, which may land in parallel; H1 registers into it).
Scope: hub enable and disable; hub tables; inbox, feeders from the mirror, coalescing, the wake
loop; circuit breaker; PM thread creation, host choice and the `ftll-captain` profile; rotation and
fallback; context injection through instruction entries; `subscribe_hub`; the hub page shell with
Overview and the PM chat beside it; sidebar Hubs section.
Owns: `ftll-commander/src/hub/{mod,inbox,wake,breaker,rotation,context}.rs`,
`ftll-protocol/src/hub/{project,inbox}.rs`, `ftll-ui/src/hub/{mod,overview}.rs`.
Evidence: scripted Fleet: enabling a hub creates a PM thread on the right machine; a worker thread
finishing on satellite 2 wakes the PM once with a batch that names it; 6 scripted churn wakes in
3 minutes trip the breaker and raise an alert; turn 41 starts a fresh session whose first message is
the rotation brief; the instruction entry on a worker's OpenCode session contains the goal and is
under the cap; a non-hub thread has no entry. Snaps of the hub page. `scripts/e2e/hub.sh` with
big-pickle: send the PM "Reply with exactly: ack" and get `ack`.

As built (H1):

- **Names.** The user's word is swarm: a hub-enabled project is one row in the sidebar's Swarms
  section (no separate Hubs section), and the copy never says hub, PM or captain. Code keeps
  COMMANDER's names.
- **State.** The construct's own subject `hub` (`ftll-commander/src/hub/mod.rs`): `hubs`,
  `hub_sessions` (every PM thread a hub had), `hub_inbox`, `hub_wakes`, `hub_feeds`. Decisions
  (`hub.enabled`, `hub.disabled`, `hub.configured`, `hub.pm_started`, `hub.tripped`, `hub.reset`)
  also go in the construct's log. Clients follow every hub with `subscribe_hub`, sent whole on
  each change as the fleet is.
- **Feeders.** Folds over the mirrors, run under the core's lock after each mirrored batch and for
  every mirror at the start of each plan; a cursor per mirror and a unique origin per event
  (`<log>:<seq>`) make a crash between the mirror's commit and the feed a gap the next feed fills,
  never a loss or a repeat. Events are timed by the construct's clock. A worker is a thread one of
  the hub's PM threads launched with `ftll_thread` (`tool_children`); its turn ending is
  `thread_completed` or `thread_failed`. `hub.wake` adds `manual_wake`.
- **Wake loop** (`hub/wake.rs`, driven by `hub::run`): nothing goes to a PM while it works; events
  gather `coalesce_ms` (10 s by default; a person's at once); the breaker is checked; the wake is
  claimed with its text in one transaction, then sent as `message.send` under
  `hub/<project>/wake/<id>/<try>` with `when_online` delivery. A restart resends the same id, which
  the satellite's receipts answer with the first outcome; a refusal (the PM busy after all) moves
  to the next try's id. The PM's turn ending marks the wake done or failed.
- **The message.** `<ftll-wake events="N">`, one line per event: the person-readable summary
  ("Split the protocol finished on studio") and, in brackets, what only the model needs (thread id,
  why it failed, its last message). The app draws it as one quiet line ("Woke: …", or "Woke for 3
  events" with a disclosure).
- **Breaker** (`hub/breaker.rs`): as §3.3; sources are named by title in the alert. Trips stop the
  loop (with an `until` for churn and the hourly cap); Resume is `hub.reset`.
- **PM threads and the profile.** Placed once per request id (`hub/<project>/pm/<n>`, machine
  fixed before sending): the pinned machine, else `Core::place` (home with a checkout, else the
  least busy online one). `ftll-captain` is applied as the session's own permission rules (FTLL's
  fixed rules, then deny `shell` and `edit`), not an OpenCode agent: 2.4.6 fixes a session's agent
  at creation and applies session rules over the agent's, so an agent's denies would never hold.
- **Rotation and fallback** (`hub/rotation.rs`): a wake due after 40 turns or 24 hours, or after 3
  failed PM turns (onto `fallback_model`, with an alert), first makes a fresh PM thread, then goes
  to it with the rotation brief ahead of the batch. The old thread stays readable; the page follows
  the current one.
- **Context injection.** Before every prompt the satellite asks `hub.context` on its uplink (2 s at
  most; without an answer the session keeps what it has) and calls `Backend::set_context`
  (`Capabilities::session_context`), which OpenCode implements as the `ftll-project` instruction
  entry plus the planner rules, writing only what changed. The construct answers only for a thread
  of the machine whose link asks. Memory and the Board join the block in H2 and H3.
- **Evidence.** `ftll-commander` `tests/it/hub_simulation.rs` (the named tests, and seeded fault
  runs: restarts mid-wake, mirror gaps, lost replies), `tests/it/tools/hub.rs` (two satellites over
  real links), `ftll-ui` `hub::tests`, scenes `hub`, `hub-waiting`, `swarms`, and
  `scripts/e2e/hub.sh`.

**H2: Memory.** Depends: H1, C7. Parallel with H3–H6.
Scope: memory files, revisions, revert, search, disk safety, requests, habits; `project_memory`
(without dream actions); Memory tab.
Owns: `ftll-commander/src/hub/memory.rs`, `ftll-protocol/src/hub/memory.rs`, `ftll-ui/src/hub/memory.rs`.
Evidence: revision conflict on a stale `expected_revision`; a worker cannot write
`INSTRUCTIONS.md`; a symlink or `..` path is refused; an agent edit that drops an open `R-n` line is
refused; promote a habit from the UI and it appears in `INSTRUCTIONS.md` with a user-signed
revision. Runtime tests and snaps for the tab. big-pickle: told to append one exact line to
`facts/test.md`, and the file has it.
- **As built.** SQLite holds every revision's full text (subject `memory`); the file in
  `<commander>/projects/<id>/memory/` is written first (exclusive temp file, rename) and the row
  commits after, and every start puts the disk back to the rows. Context injection reads rows,
  never the disk. Changes run under the core's lock with a receipt per request id. The UI calls
  `INSTRUCTIONS.md` Rules and `MEMORY.md` Notes; Requests and Habits sit under them in the index.
  Evidence: `ftll-commander` `tests/it/tools/memory.rs`, `tests/it/memory.rs`; `ftll-ui`
  `hub::memory::tests`; scenes `hub-memory*`; `scripts/e2e/memory.sh`.

**H3: Board.** Depends: H1, C7.
Scope: tasks, dependencies, leases, review state and cap, channels, posts, mentions, peer notices;
`project_board`; Board tab; the inbox events it feeds.
Owns: `ftll-commander/src/hub/board.rs`, `ftll-protocol/src/hub/board.rs`, `ftll-ui/src/hub/board.rs`.
Evidence: two workers on two satellites race to claim one task and exactly one wins; an expired
lease emits `lease_expired` and wakes the PM; completing a dependency unblocks its dependents; a
third review round is refused until a user grants it. Runtime tests and snaps.

**As built (H3).** Code: `ftll-protocol/src/hub/board.rs`, `ftll-commander/src/hub/board/`
(`mod.rs` the rules, `tool.rs` `project_board`, `view.rs` pages and `subscribe_board`),
`ftll-mcp/src/tools/board.rs`, `ftll-ui/src/hub/board/`. Tables in their own subject, `board`.

- **Statuses.** The Board uses `todo`, `in_progress`, `in_review`, `done` and `cancelled`; B3's
  `waiting`, `ready` and `blocked` are derived (a task to do with an open dependency is blocked),
  and its `failed` is `fail_task`, which puts the task back to do with the reason.
- **One writer.** Every change is `board::apply` under the core's lock: decided on the rows as
  they stand, committed in one transaction with its effects (inbox events, notices, automation
  fires) and its outcome kept under the request id, refusals too. A claim of a task the caller
  holds renews it; a completion of a task already in review changes nothing.
- **Leases** run on `Core::now`. `board::expire` runs before every change and in the Board's
  driver, which sleeps until the next lease ends; an expiry frees the task, logs
  `board.lease_expired` and puts `lease_expired` in the swarm's inbox.
- **Who may.** Any thread of the project uses `project_board` on its own project's Board; a lease
  is renewed, released, completed or failed only by its holder. Granting a review round past the
  cap is a person's `board.review_grant`; no tool action does it.
- **Inbox.** `task_ready`, `task_in_review`, `task_completed`, `task_failed`, `lease_expired`,
  `board_mention` and `board_answer`, for a swarm that is on, never for the orchestrator's own
  moves. A question or review post that names no one waits on a person (`board::needs_person`):
  the orchestrator hears of it, the Board shows it waiting, and it is in the Inbox.
- **In the Inbox.** What on a Board only a person can settle is a source of H4's decision queue
  (`board/queue.rs`): `board:grant:<project>:<seq>:<cap>.<ask>` (a review round past the cap; "Grant
  another round", or dismiss to decline) and `board:post:<project>:<id>` (a question no agent was
  asked; words answer it on the Board, dismissing settles it). Answers run through `board::apply`
  as the user under `queue/<entry>`. Each `Hub` also carries `board` (`board::Summary`), so a
  swarm's row and page count its Board items with its agents' asks: the same number the queue
  gives the rail, the dock and the home.
- **Notices** to threads a post mentions are an outbox delivered as queued messages under
  `board/notice/<id>`, framed `<ftll-board>`, at most 20 an hour per sender.
- **Pages.** `subscribe_board` answers one view (tab, labels, status, sort, offset, limit at most
  200, the open task) and sends that page again when it changes: a few indexed queries whatever
  the Board's size. The app watches one view at a time (`Outbox::watch_board`).
- **Workspace.** The Board groups the current page into Ready, Running and Review, with
  blocked and settled tasks below. Sorting by date or filtering by status keeps a single
  ordered list. Tasks created in a named swarm get its label. Replies keep the original
  post, channel and task. If a review changes while you type, the Board keeps your note
  and asks you to check the latest review before sending. Grant approves one more round.
  Run `scripts/e2e/swarm-board.sh` to exercise both review actions in the desktop app.
- **Artifacts (S5).** A task links the swarm's artifacts by slug (`artifacts` on `create_task`,
  `update_task` and `board.task_create`; an update replaces the list, at most 16). Its detail lists
  them with their titles, or "Not published yet"; an artifact's read names the tasks that link it.
  Each opens the other in the app.
- **Bounds.** 100,000 tasks and 100,000 posts a project; titles 200 characters, bodies 8 KB, 10
  labels, 20 dependencies, 16 artifacts, 10 mentions; lists 50 to an agent.
- **Not yet:** peer notices with hop limits (`notify_peer`) and grooming; the Board's part of the context block names counts and the
  caller's leases only.

**H4: Outbox and the decision queue.** Depends: H1, C7.
Scope: `notify_user`, options and answers, attention policy, quiet hours, DND, digest, catch-up
brief; the fleet-wide decision queue folding Outbox, approvals, questions and alerts;
`subscribe_fleet` queue part; "Needs you" panel, desktop notifications, dock badge.
Owns: `ftll-commander/src/hub/outbox.rs`, `ftll-commander/src/queue.rs`,
`ftll-protocol/src/hub/outbox.rs`, `ftll-ui/src/queue/`, `ftll-ui/src/hub/outbox.rs`.
Evidence: an approval raised on satellite 2 and an Outbox question from a PM both appear in one
queue in order; answering the approval from the queue resumes the run on satellite 2; an
`attention` item inside quiet hours raises no notification but is in the queue, and `urgent` does
notify; the catch-up brief lists what happened during DND. `--realtime --script`: answer a
question by clicking its recommended option and see the PM's inbox event.

**H5: Artifacts.** Depends: H1, C7, C6 (blob store), C2 (blob lanes).
Scope: versioned artifacts on the blob store, kinds, pin, archive, restore, comments with anchors;
native renderers; "open HTML in browser" from a signed, expiring construct URL; `project_artifact`;
Artifacts tab.
Owns: `ftll-commander/src/hub/artifact.rs`,
`ftll-protocol/src/hub/artifact.rs`, `ftll-ui/src/hub/artifacts/`.
Evidence: an agent on satellite 2 publishes a 5 MB image by upload and the app on the construct
renders it; publishing the same slug makes version 2 and version 1 stays readable; a comment
anchored to a text range survives a new version when the text is still there; an expired preview
URL returns 403. Snaps per kind.
- **As built.** SQLite holds artifacts, versions and comments (subject `artifact`); bodies are
  blobs in the construct's store, put there before the row (an orphaned blob, never a row naming a
  missing one). Changes run under the core's lock with a receipt per request id; publishing the
  newest version's body, kind and title again makes no version. `project_artifact` publishes
  `content` inline (56 KB) or `path`: the satellite reads it inside the caller's checkout through
  the folder's capability, uploads it on a blob lane (`artifact.blob`, 32 MB) and names it on the
  call (`ToolCall::upload`, set by the satellite, never from arguments). Anchors are quotes, found
  again in each version as drawn (Markdown's markers and line breaks don't matter) or marked
  outdated. An agent's comment `for_user` is a decision-queue entry (`artifact:<project>:<id>`);
  the user's words reply, a dismissal resolves. A version another thread publishes and the user's
  comments are inbox events (`artifact_published`, `artifact_comment`) for the lead thread. HTML
  reuses V1: the sanitizer (so 60 KB at most), the Blitz preview (`artifact.preview`, cached by
  content), and the browser page under its CSP at `/artifact/...`, a link HMAC-signed with a key
  made per construct process, 10 minutes, 403 when forged or expired. Outside agents review through
  the `artifact` tool's one-command actions. Evidence: `ftll-commander` `tests/it/tools/artifact.rs`;
  `ftll-ui` `hub::artifacts::tests`; scenes `hub-artifacts*`; `scripts/e2e/artifact.sh` (a real
  agent on the gateway publishes version 1 inline and version 2 by upload).

**H6: Automations.** Depends: H1, C7.
Scope: the scheduler, schedules, triggers, actions, pause and resume, missed-fire rule, the webhook
endpoint; `schedule_timer` and friends in `project_hub`; Automation tab with the schedule editor.
Owns: `ftll-commander/src/scheduler/`, `ftll-protocol/src/automation.rs`, `ftll-ui/src/hub/automation.rs`.
Evidence: with an injected clock: a fixed-time timer in another timezone fires at the right instant
across a DST change; a timer missed during a construct restart fires once; a webhook with the wrong
secret is refused; a "thread finished" trigger starts a templated thread on the chosen satellite.
`scripts/e2e/automation.sh`: an interval automation starts a big-pickle thread that replies `pong`.

**As built (H6).** Code: `ftll-protocol/src/automation.rs`, `ftll-commander/src/scheduler/`
(`schedule.rs` the tz arithmetic on jiff, `fire.rs` the plan and records, `hook.rs` webhooks,
`tool.rs` agents' timers), `ftll-mcp/src/tools/timers.rs` and `project_hub`,
`ftll-ui/src/hub/automation/`. Tables in their own subject, `scheduler`.

- **One clock.** The scheduler plans on `Core::now`, the construct's clock (a simulation's when it
  sets one). Fixed times are civil times in their zone: a time a clock change skips fires after the
  gap, one it repeats fires once (jiff's `compatible`). The editor's words and next three fires
  come from the construct (`automation.preview`), so the app never needs a tz database.
- **Fires are durable jobs.** A due slot, a matching event, a webhook delivery or a run by hand is
  claimed in one transaction under an idempotency key (`<id>/at/<slot>`, `<id>/on/<log>:<seq>`,
  `<id>/hook/<delivery>`, `<id>/run/<request>`), with the action as it stood. Its steps go under
  request ids made from the key (`auto/<key>/create`, `auto/<key>/brief/<try>`), the machine is
  written down before the create, and a step that may have landed marks the fire, which is then
  never given up on (an unsent one gives up after a day). A restart sends the same ids again and
  the satellites' receipts make each thread start once.
- **Missed slots collapse.** The fire takes the slot that was due and the next time is the first
  after now: a construct down for three days fires a daily schedule once, saying it was missed.
  Resume is in place: what passed while paused doesn't fire.
- **Event triggers** are a fold over the mirrors with a cursor per mirror (`automation_feeds`),
  like the hub's inbox; a mirror re-mirrored starts at its end. A thread an automation started
  never fires it again, a swarm's orchestrator ending its turn is never a trigger, and an
  automation that fires 30 times on events in an hour is paused.
- **Webhooks** share the construct's port: a link opens with `FTLL-LINK/1`, so a first byte that
  is any other capital is HTTP. Loopback, private, link-local, shared (100.64/10) and ULA peers
  only; iroh links never reach it. The secret is 32 random bytes, sealed under the loadouts' key
  as `automation:<id>`, shown once (again on a resent create), compared in constant time, never
  logged; an unknown automation and a wrong secret get the same 401. Bodies are capped at 64 KB.
- **Batches (H10).** An automation launches a batch (`Action::LaunchSwarm`): its items fixed, or
  read from a webhook's JSON body at `items_from` (a JSON pointer) when the call comes in, so a
  body without them is refused to its caller (422) and the fire carries the items it launches.
  The batch's id is made from the fire's key: a fire carried out again launches it once. Waking
  and starting threads work for named swarms too (`captain` on `WakeSwarm` and `Template`: the
  wake lands in that swarm's inbox; the thread joins its agents, placed where they run). Board task triggers
  came with H3. `project_hub` holds only the timers until H4's `notify_user` joins it.

> **Milestone B: project managers.** After H1–H6: a per-project manager with memory, a Board, a
> decision queue, artifacts and schedules, across machines.

**H7: Captains.** Depends: H1, H3, H4.
Scope: captain entity, create, promote, demote, archive, delete; crew membership and crew events
into the captain's inbox; the Drive with revisions and `captain_drive`; `CREW.md` injection;
"crew runs on"; Captain view (overview, issues, crew beside the chat, drive) and a sidebar Captains
section.
Owns: `ftll-commander/src/captain/`, `ftll-protocol/src/captain.rs`, `ftll-ui/src/captains/`.
Evidence: scripted: a captain launches three crew threads restricted to satellite 2 and all three
run there; each crew turn end reaches the captain's inbox; a crew thread's instruction entry
contains `CREW.md`; a promoted thread keeps its transcript; a captain cannot edit a file (the
profile denies it). `scripts/e2e/captain.sh`: a big-pickle captain is told to start one crew thread
with brief "Reply with exactly: pong" and then report; the crew thread says `pong`. Snaps and one
`--realtime --script` creating a captain from the UI.

**As built (H7).** Code: `ftll-protocol/src/captain.rs`, `ftll-commander/src/captain/`
(`mod.rs` tables, commands, placement; `inbox.rs`, `wake.rs`, `context.rs`, `drive/`),
`ftll-mcp/src/tools/captain.rs`, `ftll-ui/src/captains/`. Tables in their own subject, `captain`.

- **Names.** The user's word is swarm: a captain is a **named swarm**, a row in the Swarms section
  under the project swarms, opened on the swarm page's frame. Its crew is "its agents". No copy
  says captain, crew, PM or hub. Code keeps COMMANDER's names.
- **Ids and resends.** The client picks a captain's id (the name's letters and a stamp), so a
  create sent again changes nothing; another spec under the same id is refused. Changes run under
  the core's lock, decided on the rows as they stand; Drive writes keep receipts per request id.
- **The hub's machinery, scoped to a crew.** Its own tables mirror the hub's (`captains`,
  `captain_sessions`, `captain_inbox`, `captain_wakes`, `captain_feeds`); the steps are the hub's
  (`captain/wake.rs`), with the hub's breaker, rotation and wake message, under
  `captain/<id>/thread/<n>` and `captain/<id>/wake/<wake>/<try>`. A second driver
  (`captain::run`) runs beside the hub's on the same signal. Captains ride `subscribe_hub`
  (`Hubs::captains`), one stream for the Swarms section.
- **Crew.** A thread one of its threads launched with `ftll_thread` is in its crew from the launch's
  own record (`tool_children`), so a crash can't leave a launch out of it. A person adds a thread
  (moving it from another crew) or releases one; a release is a row, so the launch record never
  brings it back. A project swarm's own threads can't join; a thread is in at most one crew.
- **Inbox.** A fold over the mirrors with its own cursor, beside the hub's: a crew turn ending is
  `thread_completed` or `thread_failed`, a crew thread starting to wait on the user is the new
  `thread_waiting`. Construct questions such as `ftll_ask_user` add the same event in the
  transaction that saves the question. The captain gets the thread and machine without the
  question text. A crew member shows as waiting until the user answers or the run ends.
  An unanswered question stays in the user's Inbox. A later run has to ask to wait for it
  explicitly. Archived captains receive no events.
- **Context.** A captain's thread gets `Role::Captain` with the planner line (so its session denies
  `shell` and `edit`), its goal, how it works, its `AGENTS.md` (quoted) and its crew; a crew
  thread gets `Role::Crew` with `CREW.md` (2,000 characters, then a pointer) and its skills. Either
  goes first in the one `ftll-project` entry, the project hub's block after it in what room the cap
  leaves. Access is always the read-only planner; lifting it per captain is not built.
- **Runs on.** `RunsOn::Any`, or `Machines`: a launch with no `machine` goes to the least busy
  online one of them holding a checkout (`captain::place_crew`, called from `ftll_thread launch`);
  naming a machine overrides it.
- **Drive.** `captain_drive` (`list`, `read`, `history`, `write`, `append`); crew threads read
  `CREW.md` and `skills/` only. Every write is a revision row with its text (200 kept per file);
  the disk copy under `<commander>/captains/<id>/` is written after the commit and put back on
  every start. Clients use `captain.drive_*`.
- **Issues.** A task created on `project_board` by a captain or crew thread carries the label
  `swarm:<id>`; the page's Issues tab is the Board filtered by it.
- **Lifecycle.** `promote` keeps the thread and its transcript; `demote` ends the swarm and leaves
  its thread ordinary; `archive`/`restore` stop and resume its loop; `delete` removes its rows and
  Drive and deletes its own threads on their machines (`when_online`, under ids derived from the
  captain), keeping its agents' threads. A captain's agent may create another named swarm in its
  own project through `ftll_swarm create_named`.
- **Evidence.** `ftll-commander` `tests/it/tools/captain.rs` (two satellites over real links),
  `tests/it/captain_simulation.rs` (seeded restarts, mirror gaps, lost replies, releases);
  `ftll-ui` `captains::tests`; scenes `named-swarms`, `named-swarm`, `named-swarm-drive`,
  `named-swarm-create`; `scripts/e2e/captain-ui.sh` (`--realtime --script`) and
  `scripts/e2e/captain.sh` (real `opencode serve`, the user's gateway through BYOK).
- **Not yet:** captains notifying the user through the Outbox (only a project swarm's PM may),
  captains messaging each other by name, lifting the planner profile per captain.

**H8: Dreaming.** Depends: H2, H3.
Scope: dream runs, triggers, the dream worker and its read-only profile, coverage, `dream_inputs`
and `dream_finish`, proposals into the Board and habits, per-run revert, time cap and `partial`,
code-drift check (runs on a satellite that has a checkout); dream list in the Memory tab.
Owns: `ftll-commander/src/hub/dream.rs`, `ftll-protocol/src/hub/dream.rs`, `ftll-ui/src/hub/dreams.rs`.
Evidence: scripted dream edits two facts files and proposes one task and one habit; reverting the
run restores both files to their prior revisions; the worker's attempt to write `INSTRUCTIONS.md`
is refused; an idle trigger fires only after `idle_minutes` with `min_events` inputs; a run past its
cap ends `partial` with its edits kept; a memory line citing a deleted path is flagged.

- **As built (H8).** Code: `ftll-protocol/src/hub/dream.rs`, `ftll-commander/src/hub/dream.rs`
  (+ `dream/tool.rs` the commands and the worker's actions, `dream/queue.rs` the Inbox entry),
  `ftll-ui/src/hub/dreams.rs`. Tables in their own subject, `dream`.
  - **One live run per swarm**, claimed in SQLite under its trigger's key (`dream/start/<request>`,
    `dream/idle/<project>/<last input>`, `dream/nightly/<project>/<slot>`); a partial unique index
    refuses a second. The worker is made and briefed under request ids from the run, so a restart
    resends the same ones.
  - **Read-only** is the planner's session denies under `Role::Dream` (the context line
    `DREAM_LINE` tells a backend reading the entry back). Its memory writes are `Actor::Dream`, to
    `facts/`, `topics/`, `MEMORY.md`, while its run is live. `ftll_project_memory` passes the
    satellite's approval policy in every mode (a revision, revertible; the rules stay the user's):
    otherwise a dream's first write waits on a person, and a dream never does.
  - **Ends**: `dream_finish` (finished); the cap, a worker quiet for two minutes after its turn, or
    one asking anything (partial, its turn stopped); a worker never made in ten minutes, or failed
    before writing (failed). Finished and partial move coverage and tell the orchestrator
    (`dream_completed`).
  - **Triggers** run in the scheduler's driver (`dream::plan` beside `fire::plan`). Defaults: idle
    after 60 minutes with 5 new inputs, nightly at 03:00, a 20-minute cap.
  - **Revert** reads the run's own `memory_revisions` (signed `dream` with its thread) and puts
    each file back as the user's revision noted `revert dream <n>`, all or none; a crash part way
    is finished by the same command. A file the dream made goes back to empty (memory has no
    delete).
  - **Code drift** reaches the worker on the first `dream_inputs` page. Its satellite checks up
    to 500 citations in the project checkout. Binary, oversized and unreadable files leave symbol
    checks inconclusive.
  - Evidence: `ftll-commander` `tests/it/tools/dream.rs`, `hub_simulation::dream*`,
    `an_idle_trigger_fires_…`, `a_run_past_its_cap_…`; `ftll-ui` `hub::dreams::tests`,
    `motion::tests` on `motion-dream`; `scripts/e2e/dream.sh`.

**H9: Thread transfer.** Depends: C4b, C2. Parallel with H7, H8.
Scope: `thread.move` per §2.4 with receipts at each step, session export and import with the
handoff-brief fallback, cleanup; "Move to machine…" in the UI and `ftll_thread move`.
Owns: `ftll-commander/src/transfer.rs`, `ftll-satellite/src/transfer.rs`,
`ftll-opencode/src/session_transfer.rs`.
Evidence: a thread with one unpushed commit and one uncommitted edit moves from satellite 1 to 2:
same `ThreadId`, full transcript, commit and edit present in the new worktree, source worktree
gone; killing the construct between export and import and restarting completes the move once;
`scripts/e2e/move.sh`: after the move a big-pickle follow-up on satellite 2 answers a question
whose answer is only in the earlier conversation.

**H10: Swarms.** Depends: H7, H3.
Scope: `swarm.launch`, placement by capacity and checkout, `max_parallel`, retries, rollup,
`collect`, `ftll_swarm`; the rollup row and swarm view.
Owns: `ftll-commander/src/swarm.rs`, `ftll-ui/src/captains/swarm.rs`.
Evidence: a 12-item swarm with `max_parallel: 4` over two satellites never has more than 4 running,
uses both machines, and emits exactly one settled event; killing one satellite mid-swarm
re-places its queued items and retries its running ones per policy. `scripts/e2e/swarm.sh`: 4 items
on big-pickle, each replying with its own key.

**As built (H10).** Code: `ftll-protocol/src/swarm.rs`, `ftll-commander/src/swarm/` (`mod.rs` tables,
commands, the driver; `plan.rs` the plan and records; `tool.rs` `ftll_swarm`'s typed actions),
`ftll-ui/src/captains/swarm.rs` (+ `swarm/start.rs` the sheet). Tables in their own subject, `swarm`.

- **Names.** The user's word for the orchestrator is swarm; one ask fanned out is a **batch** in the
  app ("Start a batch", "4 at a time"). Wire and code keep COMMANDER's: `swarm.launch`,
  `swarm.cancel`, `swarm.report`, `ftll_swarm`, `swarm.rs`.
- **Ownership.** A batch belongs to a swarm: a named one (its threads join that swarm's agents) or
  a project's own, which must be on. The app starts one from a swarm's overview or ⌘K
  (`swarm.batch`); an agent with `ftll_swarm launch`, whose batch belongs to the caller's swarm
  (its chat or one of its agents, the PM for the project's own), resolved from the link; a thread
  in no swarm is refused. A launch's id is the client's (the agent's is made from its call's
  request id), so a resend launches once and another launch under that id is refused.
- **Items.** One thread per item and model, each brief its own or the template with `{key}` and
  `{input}` filled in; at most 100 agents, 32 at once, 5 tries.
- **The plan** (`swarm::plan`, run on the hub's signal by its own driver) is a function of the core
  and a clock, under the core's lock: queued items take the room under `max_parallel`, placed on
  the least busy online machine holding a checkout (the most of its own runs going there and this
  construct's batch items at work there; a named swarm's "runs on" or the batch's machines hold it
  to a set). The machine is written down before the create; the steps go under
  `swarm/<batch>/<item>/<try>/create` and `…/brief`, so a restart resends the same ids and the
  satellites' receipts make each land once. A working item is read from its thread's mirror: its
  turn ended completed is done with its final answer; failed is tried again on a fresh thread
  while tries remain (`retry.failed`); stopped by a person ends it failed.
- **A machine that goes away.** An item placed there whose create was never sent is placed again
  at once on the same try. One whose create went with no answer recorded (`swarm_sent`) may have a
  thread there, and another machine would make a second under the same request id, so it waits
  for its machine for `retry.lost_after_s` (30 s), then ends that try and a new try goes elsewhere;
  so does one whose thread is known but not yet briefed. A try that ends with its create
  unanswered (also by a cancel) has the create sent to its machine again once it is back, and the
  thread its receipt names is retired. One working there is tried again once the machine has been
  gone `retry.lost_after_s`: its old thread is kept as left behind, and if its run shows again
  (the machine came back) it is stopped, as a canceled item's run is.
- **Settling, once.** When every item has settled, one transaction moves the batch to done (or
  canceled), writes the collected report (`collect: report`: every item's final answer and the
  artifacts its thread published), appends `swarm.settled`, and puts one `batch_settled` event
  (origin `batch:<id>`, unique) in its swarm's inbox, which wakes it. A batch's threads reach the
  swarm only that way: the named swarm's feeder skips their turns.
- **Rollup** rides `subscribe_hub` (`Hubs::batches`: every running batch and each swarm's latest
  three settled in the last week). The app draws A1's `parts::batch` card in the swarm's overview
  and a batch view (each item's state, machine, tries and answer; the report once it settles;
  an item opens its thread; Cancel asks once).
- **Evidence.** `ftll-commander` `tests/it/swarm_simulation.rs` (seeded: two satellites, kills,
  dropped links, restarts, mirror gaps, lost replies, cancels; ≤ 4 at work, both machines used,
  one settled event and one inbox event), `tests/it/tools/swarm.rs` (real links: 12 items four at
  a time, sat-2 killed mid-run, its items retried on sat-1; an agent's launch belongs to its own
  swarm); `ftll-ui` `captains::swarm::tests`; scenes `motion-batch`, `batch-settled`,
  `batch-view`, `batch-view-settled`, `batch-start`; `scripts/e2e/swarm.sh` (real `opencode serve`,
  the user's gateway through BYOK: four agents each reply with their key, the report holds all
  four).
- **Not yet:** `collect: review`; picking models or machines in the start sheet (the protocol and
  `ftll_swarm` take them). Automations launch batches (see Automations, "Batches (H10)").

**P2: SSH bootstrap.** Depends: C3, P1. Parallel with H7–H9.
Scope: `ftll machines add --ssh` (push binary, stdio link, `--install`),
"Add machine over SSH" in the Machines screen.
Owns: `native/apps/cli/src/ssh.rs`, `ftll-link/src/stdio.rs` additions.
Evidence: against `ssh localhost` with a second data dir: the machine appears online, runs a
thread, and with `--install` survives the SSH session ending.

**P3: Export, import, backup.** Depends: H5. Parallel with H10.
Scope: `ftll export` and `ftll import` of construct state with checksums, a moved-to marker so two
constructs never run the same fleet, nightly SQLite online backup.
Owns: `native/apps/cli/src/transfer.rs`, `ftll-commander/src/backup.rs`.
Evidence: export from one data dir, import into another, start it: projects, memory revisions,
artifacts and Board are equal; the source refuses to start as a construct without an override;
a corrupted bundle is refused by checksum.
As built: `ftll-commander/src/backup.rs` (`snapshot`, `bundle`), `native/apps/cli/src/transfer.rs`,
`ftll-ui/src/settings/backups.rs`, protocol `backup.*` (48). The bundle carries the databases,
blobs and reach choice, and sealed under a passphrase the secrets key and the construct's identity
(certificate, iroh key), so paired machines keep trusting it and iroh links find it at its new
address; TCP-linked machines need its new address. It leaves out the local token (made again),
Executor's own install (`executor/`) and memory's and Drives' files on disk (written again from
the database).
Backups live in `<data>/backups/<name>/` with blobs hard-linked; `backups.nightly` and
`backups.keep` (7) are construct settings. While a backup runs, the visible Backups page
polls for completed database copies. The first copy determines which mirrors to include.

An admin can export a selected backup with `backup.export`. The Construct writes a checksummed
archive under `<data>/exports/<sha256>` (folder mode 0700). Exports survive backup rotation.
Only an admin can fetch one with `backup_get`. The app verifies its length and SHA-256 on a
blob lane before replacing the chosen file. Keep this file private. It contains your projects,
threads and settings. It carries no identity or Vault keys.

Stop the original Construct and run `ftll backup restore FILE` there. Restore checks the
archive, database integrity and Construct log ID before saving the current state as a
`before-restore` backup. Use `ftll backup restore NAME` to undo. For a move to another
machine use `ftll export FILE --move` and `ftll import FILE`.

**H11: Hub finish.** Depends: H2–H7.
Scope: Threads tab with the five groups, PM view filter and folded inbox cards, cross-project
`message_project` and `list_hubs`, `bootstrap_project`, Board grooming, role tags on usage.
Owns: `ftll-ui/src/hub/threads.rs`, `ftll-commander/src/hub/{federation,bootstrap,grooming}.rs`.
Evidence: a message with hop count 3 is refused; a bootstrap retried with the same dedupe key
creates nothing twice; snaps of both filter modes.

> **Milestone C: captains, swarms and dreaming.** After H7–H11 and P2–P3.

### 7.3 Order and parallelism

```text
wave 0   merge composer → approvals → transcript → sidebar
wave 1   C1
wave 2   C2
wave 3   C3 ‖ C4a → C4b
wave 4   C5 ‖ C6 ‖ C7 ‖ H1 ‖ P1                         → Milestone A
wave 5   H2 ‖ H3 ‖ H4 ‖ H5 ‖ H6                         → Milestone B
wave 6   H7 ‖ H8 ‖ H9 ‖ P2
wave 7   H10 ‖ H11 ‖ P3                                 → Milestone C
```

T3 parity units that are not in this plan (git, terminal, diff pane, palette, settings, accounts)
run alongside from wave 4 on. They are satellite features and reach the app through the construct's
routing with no extra work; the terminal unit uses the lanes from C2.

### 7.4 Risks to resolve early

1. **Caller identity for MCP calls** (C7): resolved. OpenCode 2.4.6 names the calling session in
   each `tools/call` (`_meta["ai.opencode/sessionID"]`); see §3.7 "As built".
2. **Experimental OpenCode endpoints**: runtime MCP, config patch, instruction entries, session
   export and import are all under `/api/experimental` in 2.4.6. Each use sits behind a
   `Capabilities` flag in `ftll-opencode` with a fallback (restart with new config; prompt-prefix
   context; handoff brief), so an OpenCode bump cannot break the build.
3. **Mirror latency and size** (C4a): measured in the unit; if the mirror write is the bottleneck,
   publish to subscribers before the commit and commit in batches, as the satellite already does
   for backend events. The mirror roughly doubles transcript storage; text is small and blobs are
   not mirrored.
4. **big-pickle obeying tool-call briefs**: the e2e scripts depend on a free model calling a named
   tool. Each script retries once and the scripted-backend test is the gate; the real-model script
   is the proof.

### Slack Socket Mode

The bridge is off by default. It connects one workspace, channel and member to one project's
swarm. The construct opens an outbound Socket Mode connection. It has no public callback URL.

1. Turn on Socket Mode, the Home tab, Interactivity and Event Subscriptions for your Slack app.
   Give it an app-level token with `connections:write`. Subscribe to `app_mention` and
   `message.channels` or `message.groups`, with `app_mentions:read` and the matching
   `channels:history` or `groups:history` bot scope. Install the app and invite it to the channel.
2. Save the app token and bot token in the construct's vault with `ftll secret set SLACK_APP_TOKEN`
   and `ftll secret set SLACK_BOT_TOKEN`. Enter the values at the prompts.
3. Enable the project's swarm. Under Settings › Notifications › Slack enter its project ID.
   Use Choose to look up the bot's workspace, channels and members by name, or enter IDs by hand.
   The picker reads Slack only when opened. It needs `channels:read` for public channels,
   `groups:read` for private channels and `users:read` for members. Manual entry works without
   those scopes. Turn on Connect to Slack when ready. An administrator can also
   set `slack.project`, `slack.team`, `slack.channel`, `slack.user` and `slack.enabled` through
   `ftll_settings`. An incomplete configuration stays disconnected.

Mention the app to wake the swarm. Replies by the same member in that conversation reach the
swarm too. FTLL keeps the most recent 256 thread bindings. The member's Slack Home tab shows
the ten newest attention and urgent notices with their choices. Use FTLL to answer choices longer than 75 characters.
The bridge never posts the notice body, approval requests, secret requests or transcripts to
Slack. Answering in either app settles the same Inbox entry. Turning the bridge off stops new
updates. Slack may still display its last Home view until the app is removed or reconnected.

### Multi-stage batches

Pass an ordered list of follow-up prompts as `stages` in `ftll_swarm` or a launch-swarm
automation. For example, this call from a swarm runs three steps on each crate, then reviews
each final result.

```json
{
  "action": "launch",
  "title": "Check dependencies",
  "brief": "List outdated dependencies in {key}. Do not edit files.",
  "items": ["ftll-store", "ftll-link"],
  "stages": [
    "Check the suggested upgrades against the workspace's Rust version.",
    "Write an upgrade plan from the compatible versions."
  ],
  "collect": "review",
  "max_parallel": 2
}
```

Each step starts a new thread with the previous answer (up to 10 KiB) and thread ID. A step
can read the earlier thread for more detail. Separate worktrees do not carry uncommitted edits
forward. The construct saves the result and queues the next step in one transaction. After
the configured retries, failure ends just that item's chain. Cancel stops the whole batch.
The batch reports once, after all chains finish. The limit is seven follow-ups, 4 KiB per
prompt and 100 agents total including model variants and reviewers.
