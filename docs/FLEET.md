# Build hosts, simulator hosts and device mirrors

Status: design, 2026-12-14 (unit F1). Written against main at `95be292` (protocol 90) and Simlock
0.11.0 as published on npm.

## 0. The ask

> we want mobile development to be good. So We also want this concept of a build machine, right,
> that the construct has access to [...] build machines can be Linux or Mac or Windows depending on
> what you need to build [...] We need iOS and Android device mirrors live streaming from those
> [...] we need to automatically integrate Simlock. That'll be our way that agents sort of reach
> out. [...] these Mac or Linux machines can also be simulators and build hosts, one or the other or
> both [...] Just make sure whatever you're doing is idiomatic, it's canonical, it's backed by
> research into what industry professionals do.

In one sentence: any paired machine can offer **builds**, **devices**, both or neither; an agent on
any machine asks FTLL for a build or a device by what it needs, not by where it is; and the app
shows a leased device's screen live and lets a person drive it.

## 1. What professionals do

| System | What it teaches us | Source |
| --- | --- | --- |
| Buildkite agents | A host runs an agent with **tags** (`queue=mac`, `xcode=16`); a step names the tags it needs and any free matching agent takes it. Tags are free-form key=value; the agent sets OS and hostname tags itself. Checkouts persist per pipeline between jobs, which is the main build cache. | [Agent tags](https://buildkite.com/docs/agent/v3/cli-start#agent-targeting), [queues](https://buildkite.com/docs/agent/v3/queues) |
| GitHub self-hosted runners | **Labels**: a runner gets `self-hosted`, its OS and arch automatically, plus custom ones; a job's `runs-on` lists labels and runs only where all match. One job per runner at a time; scale with more runners. The work directory persists between jobs. | [Labels](https://docs.github.com/en/actions/hosting-your-own-runners/managing-self-hosted-runners/using-labels-with-self-hosted-runners) |
| Bazel remote execution (REAPI) | Inputs are a **content-addressed tree**; the client asks the server which digests it is missing (`FindMissingBlobs`) and uploads only those. Workers match on **platform properties** (`OSFamily`, `container-image`). Outputs come back as digests. | [REAPI](https://github.com/bazelbuild/remote-apis/blob/main/build/bazel/remote/execution/v2/remote_execution.proto) |
| Nix remote builders | `/etc/nix/machines` lists builders with **system types**, **supported features** (`big-parallel`, `kvm`) and **max jobs**; a derivation goes to a builder whose features cover its `requiredSystemFeatures`. Only missing store paths are copied (`nix copy`). | [Distributed builds](https://nix.dev/manual/nix/stable/advanced-topics/distributed-builds) |
| Xcode Cloud, EAS Build | Hosted Mac builders selected by **Xcode version / image** per workflow; the project is synced from a commit, logs stream, artifacts (`.ipa`, `.app`, `.apk`) are kept per build, and caches (CocoaPods, DerivedData, node_modules) are restored by key. | [EAS caching](https://docs.expo.dev/build-reference/caching/), [Xcode Cloud environment](https://developer.apple.com/documentation/xcode/xcode-cloud-workflow-reference) |
| Tart, Orka | macOS hosts are pets: you scale by adding Macs (or Apple-licensed VMs, two per Mac) and **labelling** them; CI agents run inside. | [Tart](https://tart.run/), [Orka](https://www.macstadium.com/orka) |
| Simlock | One **lease** per agent; a host's daemon creates, boots, checks and cleans devices, queues requests when full, and expires leases by TTL. Workers join a gateway; screen as framed h264 over HTTP; input over a WebSocket. | [Docs](https://incubator.callstack.com/simlock/docs/introduction), npm `simlock@0.11.0` |
| idb, simctl, scrcpy, emulator gRPC | The per-platform primitives Simlock drives: `simctl` and Meta's `idb` for iOS simulators, scrcpy's h264 stream and control socket for Android, the emulator's own gRPC screen and input. | [idb](https://fbidb.io/), [scrcpy](https://github.com/Genymobile/scrcpy), [emulator gRPC](https://android.googlesource.com/platform/external/qemu/+/emu-master-dev/android/android-grpc/) |
| mobile-mcp, XcodeBuildMCP, sim-use, Maestro, Appium | Agents drive devices through a small tool surface: list, boot/lease, screenshot, tap at coordinates, type, read the accessibility tree, build and install. They all assume the device is on the agent's machine; none spans a fleet. | [mobile-mcp](https://github.com/mobile-next/mobile-mcp), [XcodeBuildMCP](https://github.com/cameroncooke/XcodeBuildMCP), [Maestro](https://maestro.mobile.dev/), [Appium](https://appium.io/) |

What the systems agree on, and what FTLL copies:

1. **Hosts advertise, jobs require.** A host carries labels (some detected, some typed by a person);
   a job lists the labels it needs; matching is "all of them". Nobody routes by host name by
   default, though everyone allows it.
2. **One slot is one job.** Concurrency is a per-host number, not a scheduler.
3. **Ship what is missing, by content hash.** A commit the host already has is a name, not bytes.
4. **Keep the host's workspace warm.** The cheapest cache is the last checkout of the same project
   on the same host, with its ignored build outputs left in place.
5. **A device is leased, never shared.** One holder; a TTL is the safety net for every crash.

## 2. Machine roles and labels

A satellite (macOS or Linux; Windows satellites aren't supported for now) **runs threads**, is a
**build host**, a **device host**, any mix, or none. Runs threads is on unless turned off; the
other two are off until turned on. A machine can be a construct, a thread satellite and a build
and simulator machine at once. A role is an admin's choice per machine, on the Machines screen or
from the CLI:

```sh
ftll machines role mac-studio --build on --devices on
ftll machines role forge --threads off --build on --build-slots 4 --labels "gpu fast"
ftll machines role mac-studio --devices off
```

**A build and simulator machine** turns Runs threads off and Builds and Devices on
(`Roles::dedicated`). It takes no new thread; threads already on it stay. Placement skips it for
a new thread, and a thread asked for there by name is refused with what to change.

**Starting roles ride the pairing.** `ftll pair --as thread-satellite|build-machine` (or
`--roles threads,builds,devices,3d`, and the Pair sheet's presets) store the roles with the
one-time code, and redeem keeps them on the device. `ftll join --as`/`--roles` can only narrow
them, through the satellite's registration. The construct writes the result as the machine's
`fleet.*` settings in the same core turn as its first registration, before it is online, and only
while it has no roles of its own; Devices turn on only where its labels show Xcode (macOS) or the
Android SDK. `thread-satellite` is threads and 3D; `build-machine` is builds, devices and 3D.

**Draining** (`fleet.cordon`, `ftll machines role M --cordon on`): a machine takes no new thread,
build or lease, while what runs there finishes; its tile says Draining.

**Offload by default.** A thread satellite keeps its compute for its agents: `ftll_build` and
`ftll_device` go first to a dedicated build or simulator machine, then to any other machine with
the role, and to the caller's own machine only when nothing else fits or has room. Every result
says where it ran and why (`ran_on`: "forge, the build machine", "laptop, this thread's own
machine: no other build machine could take it"). Each thread's per-turn context (`hub.context`) tells
its agent, whenever another online machine builds or hosts devices, to run builds, test suites and
simulators through those tools rather than its own shell, keeping quick checks (formatting, lint,
type checks, one focused test) local.

On the Machines screen an admin turns each role on with a switch on the machine's tile. Both
write the same settings, for that machine alone.

Roles are machine-scoped settings (`docs/ARCHITECTURE.md`, `settings`), so they ride the config
bundle the construct already pushes and survive a construct restart:

| Setting | Type | Default |
| --- | --- | --- |
| `fleet.threads` | bool | on |
| `fleet.cordon` | bool (Draining: nothing new goes there, running work finishes) | off |
| `fleet.build` | bool | off |
| `fleet.build_slots` | 1 to 16 | 1 |
| `fleet.devices` | bool | off |
| `fleet.labels` | list of `key` or `key=value`, up to 32 | empty |

Each satellite **detects its facts** when it registers and every ten minutes after, off the Tokio
workers, and sends them in its `Registration` (`labels`) and on change as a `machine.labels`
notice. The construct keeps them in memory beside load and backend health, and serves each
machine's roles and labels together as `FleetMachine::host` (protocol 92):

| Label | How it is found |
| --- | --- |
| `os=macos` / `linux` / `windows`, `arch=arm64` / `x86_64` | the satellite's own build |
| `xcode=16.4` | `xcodebuild -version` (only when `xcode-select -p` is a full Xcode) |
| `android-sdk=35`, `android-emulator` | `$ANDROID_HOME` or `~/Library/Android/sdk`, newest `platforms/android-*`, `emulator/emulator` present |
| `hardware=Mac-Studio` | On macOS, only the model family from `system_profiler`. Spaces become hyphens. |
| `java=21` | `java -version` |
| `msvc=17` | `vswhere -latest -property catalog_productLineVersion` |
| `node=22`, `rust=1.92`, `swift=6.1` | `node -v`, `rustc -V`, `swift --version` |
| `simlock=0.11.0` | `simlock --version` |
| `android-emulator` | `emulator/emulator` in the SDK |

On macOS, `java` is asked only after `/usr/libexec/java_home` answers, because `/usr/bin/java`
offers to install a JDK in a window when there is none. A tile names what keeps a device host
from working ("Simlock isn't installed", "Needs Xcode or the Android SDK to host devices").

Detected labels and the admin's `fleet.labels` merge into one list. Matching is GitHub's
`runs-on` rule: a job's labels must all be present; `key` matches any value; `key=value` matches
exactly; `xcode>=16` compares versions. The construct shows each machine's labels on its tile and
`ftll_build hosts` lists them, so an agent sees what it can ask for.

Capacity is labelled the same way: `build_slots` builds at once, and for devices the host's Simlock
capacity (`simlock config get capacity`) as reported by its daemon.

### Thread admission

In Machines, choose Controls or select a machine on the map. With a limit of four,
Threads shows `1/4` when one slot is busy. Without a limit, the tile shows how many
threads are running. Several runs on one thread occupy one slot.

In Settings, open Machines and choose Manage beside the machine. Set Threads at once,
or click its thread count in Worker tools to reach the same control. From a shell, use
`ftll machines role studio --thread-slots 4` to set four slots and `--thread-slots off` to
remove the limit. An admin device can use `ftll_settings` with action `set`, key
`threads.slots`, level `{"on":"machine","machine":"studio"}` and an integer value.
`ftll_machine list` reports `running_threads` and the optional `thread_slots` limit.

Automatic placement skips full machines, including the home machine. If all are full,
choose a machine explicitly to queue there. The satellite makes the final decision in
case another thread starts between the last load report and the first message.

A satellite reads `threads.slots` from its machine settings. With no value or a value of zero,
threads run without a cap. A positive value limits how many threads the satellite can start at
once. A steer joins an active thread in its current slot. Lowering the cap leaves every running
thread alone.

When the machine is full, the satellite records the message, its place in line and its receipt
together. The thread snapshot marks it `waiting_for_slot`. Freeing a slot, raising the cap or
restarting the satellite gives the oldest ready thread the next turn. Removing the message
cancels its wait. A Construct errand with a deadline stays in the Construct's errand table so it
can still expire or pause before its first turn.

## 3. Builds

### 3.1 The tool

One MCP tool, `ftll_build`, beside the other `ftll_*` tools. Its caller (thread, machine) comes from
the link, never from arguments (AGENTS.md). Actions:

| Action | Arguments | Answer |
| --- | --- | --- |
| `hosts` | | Each build host: name, labels, slots, builds running and queued, online. Empty with a sentence when there is none. |
| `run` | `command` (a shell line, run by `sh -c` or `cmd /C`), `labels` or `host`, optional `target` (display name), `dir` (inside the checkout), `env` (up to 32 pairs), `artifacts` (globs, up to 16), `timeout` (default 30 min, at most 4 h), `key` (an idempotency key), `wait` (seconds to block, default 0, at most 600) | The build id and its state; with `wait`, its exit code and the last 32 KB of its log if it finished. |
| `status` | `build` | State, host, target, progress, exit code, times, artifact list. |
| `logs` | `build`, `after` (a byte offset) | Up to 32 KB from `after` and the next offset. |
| `cancel` | `build` | The final state. |
| `artifacts` | `build`, `into` (a folder in the caller's checkout) | The files written, with sizes. |
| `list` | | The caller thread's builds, newest first, up to 50. |

The Construct reads Ninja’s `[completed/total]` line prefix and Cargo’s `Building [bar] completed/total`
from the log. A wrapper can print the same prefix. Builds without a count show their state and
elapsed time. The last reported count stays with the build, even when it fails or stops.

The description says what it is for in one line ("Run a command on one of the user's build hosts,
such as a Mac with Xcode or a Linux box, with this thread's code") and tells the agent to call
`hosts` first. When the fleet has no build host the tool is still listed (a tool list that changes
under a running session is a cache miss in every harness) and `hosts` explains how to add one.

A thread asks; the user decides. `run` executes commands on another machine, outside the thread's
sandbox, so it follows the thread's permission mode: under `full-access` it runs, otherwise the
first `run` on each host raises an approval in the Inbox ("Run builds on mac-studio for this
thread?") and an approval of "always" becomes a `thread.grant` for that host.

### 3.2 Workspace sync

The build runs on the caller's **exact tree**: its commit plus its uncommitted changes. FTLL
ships the least it can, the way REAPI and `nix copy` do:

1. The caller's satellite reads `HEAD` and the dirty state: `git diff --binary HEAD` (staged and
   unstaged tracked changes) and a tar of the untracked, unignored files
   (`git ls-files --others --exclude-standard -z`), each capped at 64 MB, each a blob.
2. The host keeps one bare mirror per project (`<data>/builds/<project>/repo.git`). The construct
   asks the host whether it has the commit (`git cat-file -e`). If not, the caller makes a git
   bundle of `HEAD` excluding the commits the host reports as its newest synced heads
   (`git bundle create - HEAD --not <heads>`), which is a thin pack of only the missing objects.
3. Bundle, diff and tar move as blobs on `ftll-link` lanes (iroh between machines; relayed by the
   construct, as `blob.get` and `blob.put` already are). Blobs are content-addressed, so a retried
   or repeated build sends nothing twice.
4. The host fetches the bundle into the mirror, then prepares a slot's work tree
   (`<data>/builds/<project>/slot-<n>`): `git checkout --force --detach <commit>`,
   `git clean -ffd` (not `-x`, so ignored build outputs stay as the cache), `git apply --binary`
   the diff, and unpacks the tar, every path confined to the slot after symlink resolution.

A project without git is refused with an explicit error; FTLL does not rsync arbitrary folders.

### 3.3 Logs, artifacts, cache

- **Logs.** The host runs the command in its own process group with stdout and stderr merged,
  appends to `<build>/log` and streams it on a `Tail` lane to the construct, which keeps the last
  1 MB per build and serves `logs` and the app. The full log stays on the host for 7 days and is
  fetched on demand.
- **Artifacts.** When the command ends, the host expands the `artifacts` globs inside the slot
  (confined, no symlinks out), hashes each file into its blob store (each at most 1 GB, 4 GB in
  all) and records them on the build. `artifacts into` streams them to the caller's machine and
  writes them under the folder named, confined to the caller's checkout. The app offers them for
  download too. A `.app` bundle is tarred first.
- **Cache.** The warm slot work tree is the cache (Buildkite, GitHub runners). The construct
  prefers the host and slot that last built the same project, so `target/`, `DerivedData`,
  `.gradle` and `node_modules` survive. Tool-level caches (`~/.gradle`, `~/.cargo`, sccache, ccache)
  are the host's own and shared across projects as they would be for a person. FTLL adds no remote
  cache service.

### 3.4 Queue, cancel, failure

The **construct owns the queue**, in its store (a `build` subject with its own migration list).
A build is `queued → syncing → running → succeeded | failed | cancelled | lost`.

- Placement picks, among online hosts with the `build` role whose labels match and a free slot:
  the host that last built this project, then the fewest builds running. No free slot: the build
  waits, first in, first out per label set. A claim is one SQLite transaction.
- `cancel` of a queued build removes it; of a running one, sends `SIGTERM` to the process group,
  then `SIGKILL` after 10 s (on Windows, `TerminateJobObject`).
- A host whose link drops keeps running its builds and keeps its own record. On reconnect it
  reports every build it holds; the construct reconciles. A host gone for longer than the build's
  timeout marks its builds `lost`.
- A thread that is deleted or archived cancels its queued and running builds. Each thread may have
  4 builds queued or running at once; each fleet 64 queued.
- `run` with the same `key` from the same thread returns the first build (idempotency); the tool
  call's request id makes a resend safe without one.

### 3.4.1 As built (F2)

Code: `ftll-protocol/src/build.rs`, `ftll-commander/src/build/` (`queue`, `drive`, `logs`, `tool`),
`ftll-satellite/src/build/` (`tree`, `host`, `pack`), `ftll-mcp/src/tools/build.rs`. Protocol 94.

- **Queue.** `builds` and `build_slots` in the construct's database (subject `build`). Placement
  runs whenever a build is queued or ends, a link comes or goes, the fleet changes, and every 5 s
  (roles and labels change with settings); it ranks a free slot that last built the project first,
  then the host with the fewest builds running. A thread's `key` and the call's request id both
  join a repeat to the first build.
- **Approval is per thread, not per host.** The host is picked when the build is placed, after the
  asking, so the question names the labels or host asked for: "Run a build on a host with xcode>=16
  for this thread?" with Allow once, Always for this thread, Decline. Full access skips it.
- **Sync** is §3.2 as written. A host's mirror keeps a ref per synced commit (the newest 32), which
  are the commits `build.have` reports and the next bundle leaves out. Measured
  (`ftll-satellite/tests/it/build.rs`): a 3,000-file repository with staged, unstaged, deleted,
  untracked and ignored changes sends 7.5 MB the first time and about 500 bytes for the next commit
  with the same dirty state, and the second build finds the first's `target/` in its slot.
- **Untracked files and folder artifacts** travel in FTLL's own small pack format
  (`ftll-satellite/src/build/pack.rs`), not tar: paths checked, nothing written through a symlink,
  symlinks made last.
- **Logs.** The host writes `runs/<build>/log` (with `[ftll]` lines for sync, the command and the
  exit); the construct watches it on a `Tail` lane from the byte it has, so a dropped link resumes
  where it stopped, and keeps the last megabyte (`<build>.<base>.log`, rotated without losing its
  offsets). `logs` pages 32 KB at a time.
- **A host's restart** loses the builds it was running: they read as failed with "This machine's
  FTLL stopped during the build." A host gone longer than a build's timeout plus a minute loses it.
- A thread archived or deleted cancels its open builds: the placement loop checks after every mirrored
  batch and at start, from the thread's state rather than the events, so a restart between them
  still catches it.
- Machines → Builds filters by host. The thread panel shows only that thread’s builds. Select a
  target to follow its last lines and reported count, stop the build or open the retained log.
  Previous and Next move by 32 KB. Returning to the build shows the latest output.
- `bash scripts/e2e/builds.sh --desktop` runs the native window against a disposable build host.
  Its scripted build waits on a pipe while the test reads both pages and stops it.

### 3.5 Windows build hosts

The satellite runs as on any machine. Commands go through `cmd /C`, process groups are job
objects, the slot lives under `%LOCALAPPDATA%\ftll\builds`, and `msvc`, `windows-sdk` labels come
from `vswhere`. Nothing else differs.

## 4. Devices through Simlock

### 4.1 Decision: FTLL is the gateway

Simlock can put many workers behind its own gateway. FTLL does not use it. Each device host runs
Simlock's ordinary **single-host daemon**, listening on loopback only, and FTLL's construct routes
leases between hosts over iroh as it routes everything else.

Why:

- **No extra infrastructure.** Simlock's gateway "does no TLS"; workers dial it by WebSocket at a
  host name, behind a reverse proxy with a certificate, or in plain text on a trusted network
  (Simlock docs, "Set up a gateway behind HTTPS"). FTLL already has an authenticated, encrypted
  link between every pair of machines it knows.
- **One trust system.** Only machines paired with the construct take part; Simlock's `slk_` tokens
  never leave the host they were made on.
- **Leases belong to threads.** FTLL needs every lease tied to a thread to release it when the
  thread settles and to show it in the right place. Routing leases itself gives it that for free.
- **What we give up** is Simlock's fleet-wide warm-pool routing. Placement by labels and free
  capacity covers fleets of a handful of Macs; each host's own Simlock still queues, warms and
  cleans its devices.

### 4.2 Install and manage

A device host needs Node 22.13+ and, for iOS, Xcode; for Android, the SDK with the emulator. Those
are the user's tools, like `gh`. When an admin turns on `fleet.devices` on a machine without
Simlock, its tile says "Simlock isn't installed" and offers Set up Simlock, which says what it will
do and waits for a confirmation, then runs (`fleet.setup`, admin only):

```sh
npm install --global simlock@0.11.0           # skipped when 0.11.0 is already there
simlock config set capabilities.stream.enabled true
simlock config set capabilities.input.enabled true
simlock config set http.enabled true          # 127.0.0.1:4701, loopback
simlock daemon install                        # launchd / systemd user unit
simlock daemon restart                        # takes the configuration
simlock token create --role operator --label ftll   # skipped while FTLL's token still works
```

The token is kept in the satellite's data folder (`simlock.token`, mode 0600), and Simlock's
address beside it when it isn't the default (`simlock.url`). Simlock 0.11.0 is pinned; running
setup again installs the pinned version. `ftll doctor` runs `simlock doctor` on a
machine that has Simlock and shows its findings among FTLL's (a broken login service fails; the
rest are notes), and fails when FTLL set Simlock up there and it is gone.

### 4.3 Leases

A tool for threads, `ftll_device`, follows Simlock's own MCP tools so agents that know Simlock
know it: `hosts` (each online device host with its labels and problems), `lease` (`platform`, an
exact `model`, `os`, optional `host`, `physical`), `status`, `release`, and `run` (one `simctl`,
`adb` or `devicectl` command with the device filled in, as Simlock's `run_on_device`; the last
32 KB of each output). Rotating and screenshots go through `run` for now (`simctl io booted
screenshot`).

Under it, the construct sends the host's satellite `device.*` commands (`device.lease`,
`device.renew`, `device.release`, `device.run`, `device.held`, `device.catalog`, `device.setup`)
on that satellite's own link, which it takes only from its construct. The app sends `fleet.release`
and, as an admin, `fleet.setup`.

- The construct places a lease on a device host with the platform (`ios` needs `os=macos` and
  `xcode`), the labels asked for and free capacity, preferring the host the thread last built on
  so a build's `.app` is already there.
- The lease id is FTLL's: `ftll-<thread>-<n>`, passed as Simlock's `leaseId`, so creating it again
  after a crash is idempotent (`LEASE_ID_TAKEN` means "it is ours").
- The host satellite records the lease, renews it (Simlock's `POST /v1/leases/{id}/renew`) every
  five minutes while its thread has a run going or someone is watching, and releases it when the
  thread **settles**: no run for ten minutes, or the thread archived or deleted. If FTLL dies,
  Simlock's own TTL (15 minutes) frees the device.
- One lease per thread by default (Simlock's `lease.maxPerRequester` is 1); a swarm's agents each
  get their own thread and so their own device.
- On restart the host reads Simlock's `GET /v1/leases` and reconciles: a lease FTLL does not know
  is left alone (a person's), one FTLL knows but Simlock lost is marked ended with Simlock's reason.

An agent that already uses Simlock's own CLI or MCP server on a host keeps working; FTLL neither
injects nor hides it. Agents in FTLL threads get `ftll_device` because it works from any machine.

### 4.4 Physical devices

Simlock enrols a phone plugged into a host (`simlock device add --platform ios <udid>`). The
Devices view lists `simlock device attached` for each device host and offers Enrol to an admin.
Enrolled phones are leased like simulators (`physical: true`) and stream where Simlock supports it.

## 5. The device mirror

### 5.1 Transport

```text
 app                         construct                 device host satellite        Simlock (loopback)
 ─ device.watch(lease) ───▶  route ───────────────▶    GET /v1/leases/{id}/stream ─▶ capture
 ◀── lane (Screen) ──────── relay ◀──────────────── frames (5-byte header, h264)
 ── input on the same lane ─▶ relay ──────────────▶    WebSocket /v1/leases/{id}/input
```

- `device.watch { lease }` answers with a `LaneTicket` of a new kind, `Screen`. The lane carries
  Simlock's frames unchanged one way (a 4-byte big-endian length, a tag byte: meta, keyframe,
  delta, alive, ended) and input messages the other (Simlock's tag byte and JSON).
- **Nothing is captured while nobody looks.** The host opens Simlock's stream only while at least
  one lane is open and closes it with the last one; the app closes the lane when the view unmounts
  or the window is hidden. Two viewers of one device share one upstream; a late joiner waits for
  the next keyframe (Simlock sends one at least every 5 s).
- Bounds: one frame at most 8 MB (Simlock's own limit), 4 watchers per device, and the lane's
  credit window means a slow viewer drops to keyframes instead of buffering.

### 5.2 Decode

`ftll-video` turns frames into pictures, below `ftll-ui` and beside `ftll-client`. It is not
machine access: it is a codec, as a font rasterizer is.

- **macOS:** VideoToolbox (`VTDecompressionSession`), with a format description from the avcC
  DESCRIPTION frame and each AVCC access unit as a sample buffer, into BGRA, then straight RGBA.
  A 360 × 780 frame takes about 1 ms in release (budget 4 ms). A new DESCRIPTION starts a new
  session, and deltas before the next keyframe are skipped, so a late joiner never decodes
  against a missing reference. The crate's VideoToolbox calls are the workspace's one `unsafe`
  module (`src/vt.rs`), each with a `// SAFETY:` note.
- **The one `unsafe`.** VideoToolbox is a C API, so `native/crates/ftll-video/src/vt.rs` is the
  workspace's only `unsafe` code (decided 2026-12-14). It is contained: the crate denies
  `unsafe_code` everywhere else and `unsafe_op_in_unsafe_fn` throughout, every block carries a
  `// SAFETY:` note, and the public API is safe (no raw pointers or CF types leave the crate).
  The h264 comes from another machine, so the decoder takes anything: truncated, corrupted and
  oversized units and thousands of random ones give errors, never a crash or a hang
  (`tests/it/hostile.rs`); after a bad picture it waits for the next keyframe, and the mirror
  says "Stream interrupted" over the last good picture until one comes. Sessions are counted
  (`ftll_video::live_sessions`), and the tests check a watch gives its session back when it ends.
- **Linux and Windows:** OpenH264 (Cisco), behind the same `Decoder` (`src/oh264.rs`, no
  `unsafe` of ours: the `openh264` crate holds the FFI). The avcC's SPS and PPS go in once per
  session as Annex B, then each AVCC unit with its length prefixes turned into start codes; out
  comes YUV, written as RGBA. About 1 ms a 360 × 780 picture in release, like VideoToolbox. The
  same tests run against it (decode, stream control, hostile input, session count): the
  `openh264` feature puts it in place of VideoToolbox on macOS
  (`cargo test -p ftll-video --features openh264`), and CI's Linux job runs it as the only
  decoder.
  - *Licence.* The `openh264` crate and Cisco's source are both BSD-2-Clause. The crate builds
    the C from source with `cc` (any C/C++ compiler, as on GitHub's `ubuntu-latest`; `nasm` on
    `PATH` speeds it up but isn't needed). So nothing is downloaded at build or run time.
  - *Patents.* Cisco pays the MPEG LA h264 licence only for its own prebuilt binary, downloaded
    by the user. A source build isn't covered by it. FTLL only decodes, and only in a
    developer tool, but a commercial distribution should decide this; switching to Cisco's
    binary is the crate's `libloading` feature, a reversible build choice.
- **MJPEG**, Simlock's fallback codec: refused as unsupported for now.

The mirror always shows the whole screen: the picture is scaled to fit the room it has (in the
thread's panel, everything between the keys and the lease footer, at any panel size), never
cropped, and a touch maps back onto the device through the same fit.

In the app each watched mirror has its own decode thread ([`ftll_ui::fleet::watch`]), which
decodes straight into the mirror's `rune::NativeSurface` (`Decoder::for_surface`, ftll-video's
`surface` feature) and wakes the window. On macOS VideoToolbox decodes into IOSurface-backed
420v `CVPixelBuffer`s that the surface hands to Metal as they are: no CPU copy and no colour
conversion (`PixelBuffer::from_raw` is the one new unsafe call, in `vt.rs`). OpenH264 writes NV12
bytes, which the GPU converts (BGRA when a side is odd). The UI thread does nothing for a new
picture but draw it. The view rebuilds when the picture size, declared frame rate or stream
status changes. An ALIVE frame redraws nothing. A visible conversation with a lease updates its
elapsed time once a second. Decode-thread cost
per 360 × 780 picture in release: VideoToolbox 0.42 ms into the surface against 0.75 ms to RGBA,
OpenH264 0.21 ms against 0.46 ms (`surface::a_picture_reaches_the_surface_in_under_4_ms`); the
UI thread no longer uploads 1.1 MB of RGBA a picture.

### 5.3 Input

The view maps a pointer to device pixels from the meta frame's size and the input socket's
`{width, height, orientation}`:

| Gesture | Message |
| --- | --- |
| Click | `touch` begin then end |
| Drag | `touch` begin, moves at most 60 a second, end |
| Wheel or trackpad scroll | `scroll` with `dx`, `dy` in device pixels, at the device's middle |
| Typing while the mirror has focus (a press gives it focus) | `key` down and up with the USB HID usage, by the US layout, Shift around what needs it; Command shortcuts stay the app's |
| Home, lock, app switcher, back, rotate | `button` and `orientation` from the toolbar |

Input needs the `operate` scope; `read` devices can watch. The view shows when Simlock reports
`inputUnavailable` or `keyboardUnavailable`.

### 5.4 Where it lives

1. **Thread side panel.** The lease above the composer shows the model, platform, host and
   elapsed time. Press it to open Device. Live shows the frame rate Simlock declares once the
   first picture decodes. A dropped link or bad frame leaves the last good picture in place
   until the stream recovers. Expand opens the device in Machines. Release closes the inspector
   when the Construct confirms the last lease on that thread has ended.
2. **Machines screen.** A tile shows its roles and labels, then one row per build running and per
   device leased, with the thread that holds it. From Overview, open Worker tools on a device
   host to check Simlock, Baku and build capacity. An admin can switch Builds on or off and
   confirm Simlock setup on an online host. The desktop test cancels before installation.
3. **Machines › Devices** shows each lease beside its mirror and the thread that holds it.
   Connecting changes to Live on the first decoded frame. If the link drops, the last picture
   stays marked Interrupted until a fresh frame arrives. Focus enlarges one mirror and stops the other
   streams in the grid. All devices brings them back. Release returns the selected lease.
   Manage host opens that machine's controls. When leases span machines, each host has its own
   action below the grid. The desktop test uses two loopback Simlock leases. Run
   `scripts/e2e/macos.sh up::construct::device_mirrors`.
4. **Machines › Builds** lists queued, running and recent builds with their logs.

## 6. Security

- Only paired satellites take either role; a role is off until an admin turns it on.
- Builds run as the satellite's user in its slot folder, after the thread's approval rules
  (section 3.1). They are as trusted as the agent's own shell on that host would be.
- Leases are per thread and released by FTLL; another thread's agent cannot read, drive or
  release a device it does not hold (the construct checks the caller from the link).
- Simlock listens on loopback with an operator token kept by FTLL; no Simlock port is exposed.
- Watching needs `read`, driving needs `operate`, enrolling phones and roles need `admin`.

## 7. When there is no host

- No build host: `ftll_build hosts` is empty with a sentence naming the Machines screen;
  `run` fails with "No build host has os=macos xcode. Turn on Builds for a Mac on the Machines
  screen." The Builds tab shows the same sentence and the machines that could be one.
- A device host without Simlock, Xcode or the SDK: its tile names what is missing with the fix.
- A host offline: queued builds wait, leases on it show offline, mirrors show the offline ring.

## 8. Plan

| PR | What | End-to-end check on this Mac |
| --- | --- | --- |
| 1 + 2 | This doc, the mocks, and roles and labels: settings, detection in `Registration`, `machine.labels`, `FleetMachine::host`, tile switches, `ftll machines role`, `ftll_machine list`. | A real `ftll up` reports its labels; the CLI sets a role. |
| 3 | `ftll_build`: queue, sync over lanes, logs, artifacts, cancel. Unit F2. | A real build of a sample crate with a dirty change on this Mac as the build host, artifact back. |
| 4 | Simlock setup and management, `ftll_device` leases bound to threads. | Done against a real Simlock 0.11.0 in a throwaway home (setup, catalog, refusal) and a stand-in Simlock for leases. A real simulator lease needs Xcode or the Android SDK on the host. |
| 5 | `ftll-video`, `DeviceWatch` and the `Screen` lane, the mirror view with input. | Recorded h264 frames through a real construct and satellite from a stand-in Simlock into pictures, a tap to Simlock's input socket, capture stopping when the app stops watching. A real device's frames need Xcode or the Android SDK on the host. |
| 6 | Builds and Devices tabs, polish, PARITY and E2E-AUDIT rows. | All of the above from the app. |

**This Mac today** has Command Line Tools but no Xcode and no Android SDK, so the device checks
of PRs 4 and 5 cannot run on it until the user installs them. Those PRs test against Simlock's own
HTTP API with a recorded stream and say so; the live runs are listed as owed in E2E-AUDIT.

## 9. 3D modelling with Baku (B1)

Status: design, 2026-12-14 (unit B1), against Baku 0.6.1 and main at `2bf4b6c` (protocol 96).

> along with ios previews we want blender previews of something being built in realtime, not
> actual blender though [...] install one of those headless blender clones that are only for
> agents [...] so agents can also make 3D models!!

[Baku](https://github.com/anomalyco/baku) is a headless Blender 5.3 for agents: a warm daemon per
document, the `ba` CLI and an MCP server (`ba mcp`), scripts in Psychoscript (bpy in JavaScript),
exact rollback and snapshots, and isolated GPU render workers. Linux x86_64 and macOS arm64.

### 9.1 What was checked

- **Licence.** GPL-3.0-or-later (it links Blender in-process). FTLL doesn't link, ship or modify
  it: it downloads Baku's own release on an admin's say-so and runs `ba` as a separate program
  over stdio. That is "aggregate" use under GPL §5, the same as running `git`. Nothing forbids it.
- **Install.** Baku's installer takes `--version`, `BAKU_PREFIX` and `BAKU_INSTALL`, checks the
  release's ed25519 signature on `SHA256SUMS` and each archive's hash, and keeps the previous
  version for a running daemon. Measured into a throwaway prefix on this Mac: 10 s, 778 MB.
- **Speed, measured on this Mac (M-series, Metal), 640 × 360, warm session:**

  | What | Time |
  | --- | --- |
  | First `session.reset` (cold daemon) | 9.6 s |
  | First render in a session (renderer start) | 1.5 s Workbench, 2.3 s EEVEE |
  | `render.frame` preset `workbench` | 3 to 7 ms render, 6 ms in all |
  | `render.frame` preset `eevee_fast` | 39 to 44 ms render, 45 ms in all |
  | Orbit frame: `script.run` that moves the camera, renders Workbench, throws | 30 to 57 ms, camera put back |

  So a frame per committed edit costs nothing worth counting, and orbiting from the app is
  feasible at about 20 frames a second with Workbench, EEVEE when the drag ends.

- **No event stream.** Baku has no subscription to scene changes. Every edit is a tool call,
  though, and its result says whether it changed the scene (`changed`), which is all FTLL needs.

### 9.2 Opinionated default: every capable satellite gets Baku

Measured on this Mac (throwaway prefix):

| What | Number |
| --- | --- |
| Install on disk | 778 MB (a 195 MB download on macOS, 336 MB on Linux), 10 s |
| Idle, no scene open | nothing runs: Baku starts a daemon per scene on first use; `ba status` starts none |
| One open scene | editor 130 to 250 MB, plus a renderer 260 to 330 MB once it renders |
| First scene from a cold disk / warm | 9.6 s / 0.7 s |

Big on disk, free at rest, about half a gigabyte per open scene. The user's call (2026-12-14):
FTLL is an opinionated harness, so **every satellite that can run Baku gets it, and 3D work stays
on the agent's own machine**: no network hop, files are local, nothing to route.

- **Platforms.** Satellites are macOS and Linux; Windows satellites aren't supported for now (a
  coordinator decision, reversible). Baku has builds for macOS on Apple silicon and Linux x86_64;
  any other satellite (an Intel Mac, Linux on arm64) reads "Baku needs macOS (Apple silicon) or
  Linux x86_64" and its agents get no `ftll_3d`.
- **The setting is the consent.** `fleet.3d` (default on, global with a per-machine override, on
  Settings › Worker tools and each tile) and `fleet.3d_slots` (scenes at once, default 2). Where it
  is on, the satellite installs the pinned Baku in the background and the tile shows it installing,
  then its version, or why it failed with Retry. No per-machine confirmation. A client Mac (the
  app with no satellite) installs nothing.
- **Disk.** Nothing installs with less than 5 GB free; the tile says "Not enough disk for Baku:
  3.1 GB free, needs 5 GB".
- **FTLL's own Baku.** It installs into the satellite's data folder, not the user's home:
  `<data>/tools/baku` (`BAKU_PREFIX`), `ba` linked from `<data>/tools/bin` (`BAKU_INSTALL`), and
  every `ba` FTLL runs gets `BAKU_RUNTIME_DIR`, `BAKU_CACHE_DIR`, `XDG_CONFIG_HOME` and
  `XDG_STATE_HOME` under `<data>/tools`. A throwaway data folder is a throwaway Baku; removing FTLL's
  data removes it. The runtime holds session sockets, and a socket path has at most 100 bytes: a
  data folder too deep for `<run>/sockets/ftll-thr_…sock` (a macOS temporary folder, found by the
  e2e) puts the runtime in `/tmp/ftll-baku-<hash of the data folder>` (0700) instead, as Baku's own
  README advises.
- **Only real installs install by themselves**: the default data folder (`~/.ftll`) or
  `FTLL_INSTALL_TOOLS=1`; `FTLL_INSTALL_TOOLS=0` stops it. Tests and e2e runs use throwaway data
  folders, so none downloads Baku unless it asks. Retry on a tile always runs.
- **The installer** is `install.sh` from the v0.6.1 GitHub release, checked against the SHA-256 FTLL
  pins, run with `--version 0.6.1`; it checks the release's ed25519 signature and each archive's
  hash itself. Retry is `fleet.setup { machine, tool: "baku" }` (admin).
- **Labels.** `baku=0.6.1` from `ba --version`, and `gpu` where Baku renders on one (Apple silicon
  always; Linux when `nvidia-smi -L` lists a card).
- **Where it stands** goes up as `machine.tools` (installing, installed, failed, unavailable, with a
  reason), and the construct folds it with the platform, labels and settings into each machine's
  `capabilities` (§9.6), which the tile, Worker tools and `ftll_machine list` read.
- **Doctor.** `ftll doctor` names FTLL's Baku, and fails when FTLL installed it and `ba` is gone.

### 9.3 Agents: `ftll_3d`, on their own machine

One tool in FTLL's MCP, `ftll_3d`, listed only where Baku is installed and 3D is on, so the
description never offers what can't run. It runs on the satellite itself (not the construct): the
satellite's `ftll` server answers it locally, with the caller from the link as for every FTLL tool.

| Action | Does |
| --- | --- |
| `open` | This thread's scene: new (`width`, `height`, `fps`) or from a `.blend` in the checkout. Opening again answers the same scene. |
| `run` | One Psychoscript program (`code`, `params`, `post`): Baku's `script.run`, with the checkout as `root`. |
| `render` | `render.frame` (`preset`, `engine`, size, `samples`, `path`). |
| `inspect` | `scene.inspect`. |
| `snapshot`, `restore` | `snapshot.save {name}`; `snapshot.restore {name}` or `{steps: -1}`. |
| `describe` | `ba describe` and `ba guide` topics, for Baku's own reference. |
| `close` | Saves the `.blend` into the checkout and gives the scene up. |

- **A lease per thread on the local Baku.** The session is `ftll-<thread>`, so asking again after a
  crash reaches the same scene (Baku parks it, and wakes it by name). Baku itself is the record:
  `ba session.list` lists FTLL's sessions after a restart. A thread that settles, is archived or
  deleted, or does nothing for 30 minutes has its scene saved to `<data>/baku/<thread>/scene.blend`,
  the `.blend` and the last frame added to the thread as artifacts, and the session shut down.
- **Each call** is one `ba --session ftll-<thread> <command> @params.json`: stateless, so a
  satellite restart loses nothing Baku holds.
- **The skill.** Baku's own skill folder (`<data>/tools/baku/current/skills`) goes into the
  satellite's OpenCode config for its Psychoscript reference; `ftll_3d`'s description tells agents to
  use the tool, not the `ba` CLI, so the user can watch. Baku's own 42-tool MCP server isn't added:
  `ftll_3d` covers it with one tool, bound to the thread.
- **Render workers.** Baku's `ba worker join/host` lends a GPU machine's Cycles to a session for
  sequences, paired by pasted tickets. Not used: 3D is local by decision.

### 9.4 The 3D tab

The side panel offers **3D** when the thread's machine reports the 3D capability or the
agent has used a scene. Before the first scene, **Ask the agent** adds a Baku request to the
composer and leaves it for you to edit or send. The viewer waits for a completed tool call
before opening a stage lane. The stage reports the opened file's name without its directory.
New scenes and older machines can omit the name.

```text
 app                       construct        the thread's satellite
 ─ scene.watch(thread) ─▶  route ───────▶  lane (Stage): takes and frames
 ◀─ lane ──────────────── relay ◀──────── render each take while watched
 ── orbit {yaw,pitch} ──▶  relay ───────▶  one orbit frame
```

- **A take** is one committed edit: an `ftll_3d` call whose result has `changed` (`run`, `open`,
  `restore`). The satellite numbers the scene's takes.
- **Frames only while watched.** `Request::SceneWatch { thread }` answers a `Stage` lane
  (`ftll_protocol::scene`). While one is open, each new take is rendered once from FTLL's
  viewport camera with preset `eevee_fast` (Cycles at 4 samples without a GPU) and sent down the
  lane as a PNG. Always FTLL's own camera, never the agent's renders, so the filmstrip reads as
  one turntable. With nobody watching, takes are counted and nothing renders.
- **The viewport camera** is made inside a `script.run` that frames every visible standing mesh
  (flat ones, a sea or a ground plane far wider than tall, only when nothing stands) from the
  viewer's yaw and pitch (by the narrower field of view), lights a scene that has no light,
  renders with a transparent film, then throws: Baku's atomic rollback takes the camera and light
  away, and the agent's scene and undo history stay as they were (tested: nothing named
  `ftll-view` or `ftll-sun` is left).
- **A steady camera.** A viewer's frames share one framing (a sphere round the model): a new take
  keeps it while everything standing fits inside, so it cross-fades in place and the new part
  appears. Only when the model outgrows it does the camera frame anew, with 15% headroom so a
  growing tower doesn't do it every take, and that frame says `reframed` (`FrameHead::reframed`)
  so a viewer cuts instead. Measured on the lighthouse: one reframe in six takes, when the tower
  rose above the rock.
- **Orbiting.** A drag sends `orbit {yaw, pitch}`; the satellite folds every orbit and take that
  arrived meanwhile into one frame, Workbench while the drag moves and EEVEE when it ends.
  Measured warm on this Mac at 720 × 720: a draft 46 ms, a final 80 to 140 ms, end to end; the
  first EEVEE frame in a fresh data folder takes 1 to 20 s while Baku compiles its shaders.
- **Square frames**, at the panel's width up to 720 × 720, newest only, at most 8 MB. The frame
  fills the panel's height with the camera's aspect kept; the take's caption and the filmstrip
  sit at the bottom.
- **Zoom.** Scroll to magnify a frame locally, including an earlier take. Fit to view clears
  magnification. Reset view also returns the viewport camera to its starting angle.
- **Filmstrip.** Up to six numbered frames appear at a time. Pick one to keep looking at it
  while new takes arrive. Back to live or picking the newest frame resumes following the scene.
  The count uses the satellite's take numbers even when the viewer missed an edit. The status
  line shows when the agent is building the next take or rendering.
- Closing the panel stops rendering on the satellite.

Run `scripts/e2e/macos.sh up::construct::scene_viewer` to exercise the desktop against a
disposable satellite. The scripted agent uses MCP. A stand-in for `ba` supplies three existing
lighthouse renders and holds an edit open until the window shows its busy state.

### 9.5 Settings › Worker tools

One page, construct level, for the tools agents get on satellites: a machines × tools grid from
each machine's `capabilities`, each cell available, off, installing, failed or unavailable (greyed,
with its reason, never hidden). A row per tool: its switch (fleet-wide, a machine's tile overrides),
what it installs and its size, and its current default:

| Tool | Default | Installs |
| --- | --- | --- |
| Baku (3D) | on | 780 MB per machine, by itself |
| Simlock (devices) | with the Devices role | `npm i -g simlock`, on confirm |
| Executor | on | nothing (a tunnel to the construct's) |

Turning a tool off takes it out of agents' MCP config fleet-wide at once (`ftll_3d` unlisted) and
offers "Uninstall from workers", which removes FTLL's own copy on each machine.

As built (B1.6): Settings › Worker tools (`native/crates/ftll-ui/src/settings/worker_tools.rs`) is a
grid of machines × Runs threads, Builds, Devices and 3D. Its top row is each setting at
`Level::Global`; a cell sets `Level::Machine`, shows "Set here" and offers "Use default" when the
machine has its own value. Each cell reads R2's `fleet::view::channels`, the same channel the
Machines tile draws: its lamp and figure, and where the role can't run here, the dotted lamp and
the channel's reason (a short form, the whole one in its tooltip) with no switch. Devices and 3D also show their tool's version, install or
failure. "Uninstall from workers" is not built yet.

### 9.6 The capability matrix (shared with F1)

`fleet::Host::capabilities`, one `Capability { key, state, reason, version }` per role and tool,
roles first (`threads`, `builds`, `devices`, `ios`, `android`, `3d`) then tools (`baku`, `simlock`,
`executor`). `state` is available, off, unavailable, installing or failed; `reason` is one sentence
without a period naming what's missing. The construct computes it in `Fleet::host()` for every
machine; B1 adds `3d`, `baku` and `simlock`, F1 the others.

### 9.7 Plan

| PR | What |
| --- | --- |
| B1.1 | This section; `fleet.3d` and slots; `baku` and `gpu` labels; capabilities; Baku installed by itself (protocol 98); the tile; doctor; `ftll machines role --3d`. |
| B1.2 | `ftll_3d` on the satellite, the skill, settling with artifacts. |
| B1.3 | Takes, the `Stage` lane, `scene.watch`, the 3D tab with filmstrip and orbit. |
| B1.4 | Settings › Worker tools. |
| B1.5 | End to end on the gateway: "model a low-poly lighthouse on a rock" with Baku in a throwaway data folder; 5+ frames live; `.blend` and render back as artifacts. PARITY and E2E-AUDIT. |
