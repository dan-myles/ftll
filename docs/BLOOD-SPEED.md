# Measuring FTLL on a Mac

Run `scripts/blood-speed.py --window --repeat > speed.jsonl` from a clean checkout.
Use the workspace Blood toolchain, Cargo and OpenCode 2.4.6. The command builds
release programs with Rune’s `tooling` feature for `--snap` and makes five
runs, alternating which implementation goes first. Omit `--window` to keep
the apps headless. Use `--blood-only` without the Rust workspace.
The first JSON line identifies the revision and options.
Individual samples include system load and Unix time in seconds. The last lines give the median and
range for each metric. Compare like phases on the same Mac. Prefer CPU time,
instructions and counts over elapsed time under load.

Use `--only` to repeat one part and `--runs 1` for a quick investigation.

- `scripts/blood-speed.py --only launch --runs 1` starts a real release
  Blood window in an isolated fleet. It waits for the first frame with 50
  projects and 400 threads and checks that the app stays up for a further
  ten seconds. Set `--idle` to change that interval. This covers the native
  menus and URL handler that a PNG skips. An occluded window can pass after
  the initial frame and reports `hidden=1`. Use `--window` with `fleet` for
  the subsequent visible draws and a local turn.
- `edit` clones HEAD locally, warms the development build, changes one sidebar
  title, checks for the new bytes in the executable, and renders the sidebar.
  The edit through PNG row sums build and render time for each edit. It also
  measures the full changed-package check after each Blood edit. Allow room
  for a separate Cargo debug build.
- `scenes` launches each release desktop through a 2× PNG for demo, sidebar,
  board and large diff. Startup includes font loading and PNG encoding. Both
  implementations render the multi-file `git-diff-large` scene. Blood also
  renders a single 50,000-line addition with `git-diff-50k`.
- `profile` measures Blood's headless transcript with 10,000 messages,
  scroll, 200 KiB of streamed Markdown, drag, resize, typing during updates,
  and batches of 40 title changes in a 400-thread sidebar. CPU durations
  include all process threads. Allocation and buffer copy counters cover
  each batch. The first batch includes setup. The last 100 turns check for
  unwanted draws.
- `fleet` starts a private Construct and satellite, with a temporary home,
  data directory and file keychain. It creates 50 projects and 400 threads,
  imports a 512-message thread and checks shell and thread subscriptions.
  The launch measurement waits for the populated shell in Blood and a
  visible project header in Rust. The Rust script includes extra frames.
  The burst pipelines 40 renames and waits for every reply and mirrored title.
  Then 40 concurrent sends run through the installed OpenCode against a
  local provider that streams unique words. Add `--machines 3` to distribute
  projects round-robin across three local satellites with separate stores. The provider supplies deterministic
  text without remote inference. The command checks receipt of each word and
  completion of every turn. Use `--turns 1` for isolated latency or
  `--turns 0` to skip generation. Use `--repeat` for two more bursts on
  the same threads and model sessions. Pass `--repeat 59` for 60 bursts
  in total. Each role reports its absolute footprint after each burst
  against the number of completed turns. Compare first and repeat bursts
  separately. In provider-to-subscriber rows, `wall_ms` starts when the
  local provider prepares its first word and `from_send_ms` starts just
  before the client sends that thread’s command. Both end at the same
  subscriber observation. A burst shares queues, so compare whole runs
  before treating the individual words as independent measurements.

With `--window`, the command also times the Blood desktop from launch to
the first draw with all 50 projects and 400 threads, without encoding a PNG.
The desktop opens a thread, reports the draw
containing the last rename and times one provider word through the first
runner turn displaying it. This includes scheduling the Python reader.
The screen's physical presentation time and a second Mac are outside the
measurement. Keep the window visible and avoid interacting with it.
The profiler reports whether macOS considers the window hidden at each
activity sample and at both ends of idle. A hidden window can time out
waiting for a draw. The fd wake counter includes callbacks without a draw.
Use the headless mode for comparisons of server costs with equal client counts.

Use `--observe-window` in place of `--window` for an unattended memory
or idle run. It requires the populated window at startup, then records
visibility, draws and wakeups without waiting for a visible frame after
each change. It omits sidebar and provider draw timings. Neither option
forces macOS to show or hide the window.

The idle interval starts five seconds after the burst or swarm. It includes
subscriptions, heartbeats and any trailing updates. macOS interrupt wakeups
and package idle wakeups count different events. A zero package count on a
busy Mac says little about battery use. Per-process figures exclude child
processes such as OpenCode. Footprint changes can be negative when the GPU
releases startup resources. For a day of sampling with cumulative counters
every minute, use the following command.

```sh
scripts/blood-speed.py --blood-only --only fleet --runs 1 --observe-window --idle 86400 > soak.jsonl
```

For active use, add `--activity 10800 --turns 1` and reduce `--idle` to
30 seconds. The same three processes stay up for three hours, followed by
the idle interval. The driver renames a thread every minute and sends
another local turn on the open thread every five minutes. Use the activity
rows for absolute memory in MiB. The footprint summary skips startup and
compares medians of the first and last 15 readings, using shorter windows
on short runs so they never overlap. Cumulative samples stay out of
the aggregate counters. Activity turns are separate from the initial burst.
The burst, swarm, soak and idle deltas are relative to the start of each phase.

This is a developer measurement, separate from the workspace gate. Retain
the JSON locally and pass `--baseline speed.jsonl` on the next run with the
same window, machine, turn, repeat, activity and idle options. The summaries include median changes.
The command flags CPU, instruction, p95, interrupt wakeup, draw, allocation and copy counts
when every sample exceeds the previous range. Investigate these warnings
with repeated runs before drawing conclusions.

## Release follow-up on 29 December 2026

Five alternating runs per side used `--only fleet --repeat --idle 30` at
`0cf322db6` with one satellite. Each run included 40 first turns and two
more bursts on those same threads. Both sides had a single protocol client
with shell, fleet and thread subscriptions. The desktop exited after the
PNG. The CPU figures exclude OpenCode and the local provider.

| Process CPU in ms, median | Blood | Rust |
| --- | ---: | ---: |
| Construct sends shell | 1.40 | 0.91 |
| Construct opens 512 messages | 1.68 | 0.71 |
| Populated desktop through PNG | 90.56 | 134.95 |
| Construct handles 40 renames | 13.51 | 20.45 |
| Satellite handles 40 renames | 14.59 | 24.02 |
| Construct handles 40 first turns | 113.20 | 81.95 |
| Satellite handles 40 first turns | 253.20 | 159.62 |
| Construct handles 40 repeat turns | 97.82 | 61.59 |
| Satellite handles 40 repeat turns | 177.29 | 104.23 |
| Construct idle for 30 seconds | 24.73 | 13.14 |
| Satellite idle for 30 seconds | 26.26 | 19.46 |

The CPU penalty for opening a thread persisted across all five runs
(1.18–1.74 ms against 0.60–0.83). Median elapsed time was 2.13 ms against
1.29. The import limit is 512 messages. The desktop profile below exercises
10,000 in memory. The PNG cost less CPU in Blood on all runs, though Rust
renders extra frames. Elapsed medians were 214 and 185 ms, with overlapping
ranges. First-turn CPU ranges separated for both the Construct (104–141
against 69–92 ms) and satellite (210–279 against 149–170 ms).

The Construct now shares mirror readers across refreshes, checks for
changed heads in batches and reuses connections for idle jobs. The satellite
parks its shell readers until a shell or pending child needs attention.
The idle Construct and satellite recorded 133 and 177 median interrupt
wakeups in Blood and 109 and 143 in Rust. Median ending footprints were
38.2 and 38.9 MiB in Blood and 27.8 and 27.5 MiB in Rust.

### When a word arrives

Times end when the protocol subscriber reads the first unique provider
word. The table pools 200 first turns and 400 repeats per side.

| Elapsed ms, median / p95 | Blood | Rust |
| --- | ---: | ---: |
| First turn from Send | 902 / 1,443 | 1,493 / 1,956 |
| First turn from provider | 118 / 310 | 59 / 390 |
| Repeat from Send | 417 / 757 | 582 / 704 |
| Repeat from provider | 87 / 214 | 288 / 452 |

The first provider-to-subscriber median varied substantially between runs
(59–159 ms in Blood and 44–326 in Rust). A faster start can place more
simultaneous responses in the queue. Whole bursts took a median 1,373 and
1,804 ms on first sends and 634 and 612 ms on repeats. Treat elapsed
comparisons as estimates on this shared host.

In three diagnostic bursts before the SSE decoder change, the median delay
from provider to the first matching raw OpenCode line was 109, 46 and 101 ms.
That includes queues and reading the socket. Decoding and dispatch took
another 3–4 ms and forwarding through storage to the Construct socket took
7–9 ms. Cross-process times are approximate. The trace aligned clocks by
assuming zero delay on the fastest final socket read.

### Native window and input

At `c57ef5f56`, all three `--only launch` runs reached 400 threads and
survived ten seconds. Median CPU to the first populated frame was 151 ms
(150–170) and elapsed time was 214 ms (199–363). macOS reported the window
occluded. The same command caught two earlier release crashes, one in URL
handling and one in the menu callback after the first frame.

Five headless runs at that revision took 52.8 ms median CPU (46.1–53.8)
to set up and draw the 10,000-message thread. Showing the sidebar took
5.75 ms. The table gives medians of the per-run percentiles.

| Blood process CPU in ms | p50 | p95 |
| --- | ---: | ---: |
| Scroll | 0.265 | 0.510 |
| Stream 200 KiB of Markdown | 1.271 | 1.612 |
| Drag | 0.133 | 0.209 |
| Resize | 0.527 | 0.767 |
| Type during streaming | 1.096 | 1.370 |
| 40 sidebar title changes | 0.732 | 0.971 |

### Editing the sidebar

Three alternating development runs at `0a16dfff0` included the restart
check. CPU seconds from one edit through PNG were 4.60, 7.34 and 4.47
in Blood against 5.77, 6.47 and 5.60 in Rust. Elapsed medians were
6.57 seconds in Blood and 6.23 in Rust. The ranges overlap. The earlier
five-run CPU advantage below shrank on this revision and one Blood run
cost more than any Rust run. Cold setup is outside these measurements.

The changed UI package gate, including both builds and the held-reply
restart, took 167 CPU seconds with fresh output paths and 66.1 and
66.4 seconds on the next two edits. Those warm checks took 38 seconds
each by the clock. Keep the same output paths when measuring the gate.

### Worker limits on small machines

A parked Blood task releases its right to run but keeps an OS thread.
At a process limit of 1,024, the runtime allowed 254 pool threads.
An idle group of workers on each of four queues could use them all.
OpenCode recorded a complete reply while FTLL still showed the turn
running. Changing the runnable task limit alone did not fix this.

The gateway, executor and tool listeners now accept on one task each
and start up to 64 native workers on demand. Each returned HTTP 503 on
connection 65 and served requests again when space returned. The Construct
starts handlers for queued requests. The catalog child reaper runs
separately so it can start even with all 64 workers occupied.

The restart check in [the Blood gate](BLOOD.md) counted 80 OS threads
idle and 81 with a model reply held open, including threads outside the
pool. The previous build reached 126 idle under the tighter limit of
512 and failed the check. With the changes, a separate release run at
512 completed 120 turns across three local satellites. With a tool wait,
an event stream, silent peers and two held model requests, SIGTERM to
exit took 5 ms at 76 threads against 10 ms at 317 before. This single
sample checks for a stuck shutdown. SIGTERM ends the process directly.

### Reusing thread ownership

In a three-satellite sample, 485 of 538 samples in the chief context
merge were locating the thread again. In a separate repeated-open trace,
269 of 941 session-step samples were attaching the live stream, including
235 opening mirrors. Both paths now reuse the holder selected when
reading the thread. This keeps the transfer pin and duplicate check in
one lookup. Alternating two builds in reverse order on the second pass,
each with ten batches of 180 subscribe and unsubscribe cycles in total,
reduced median Construct CPU per cycle from 1.58 to 1.23 ms. Every open
returned the same 512-message transcript.

### Three local satellites

Three alternating release runs per side at `0a16dfff0` used
`--only fleet --machines 3 --repeat --runs 3 --idle 15`. The desktop
exited after rendering the PNG. Each run checked 400 threads across
all mirrors and completed 120 turns. Satellite rows sum all three
processes per burst before taking the median.

| Process CPU ms, median | Blood | Rust |
| --- | ---: | ---: |
| Populated desktop through PNG | 94.71 | 132.82 |
| Construct opens 512 messages | 1.28 | 0.80 |
| Construct handles 40 renames | 13.08 | 16.29 |
| Construct handles 40 first turns | 142.77 | 58.05 |
| Satellites handle 40 first turns | 241.99 | 157.07 |
| Construct handles 40 repeat turns | 101.55 | 45.41 |
| Satellites handle 40 repeat turns | 198.73 | 105.42 |
| Construct idle for 15 seconds | 18.47 | 10.14 |
| Satellites idle for 15 seconds | 5.46 | 9.57 |

The first burst cost more CPU on every Blood run, both on the Construct
(115–146 vs 55–62 ms) and the satellites (239–249 vs 156–158 ms).
The 120 first words per side reached the subscriber in a median 97 ms
from the provider in Blood and 85 in Rust. The 240 repeats took 98
and 160 ms. In another set of three runs without the PNG, the same
medians were 78 and 77 ms on first turns, 71 and 140 on repeats.
These are loopback observations. A second physical Mac, a remote model
and the display refresh would all change what the user sees.

### Memory and wakeups

All activity runs used 50 projects, 400 threads, one rename each minute
and one local turn every five minutes. The table compares the first and
last 15 one-minute footprint samples after startup. At `dbe08d6e6` the
release window stayed hidden for the full 52.5 minutes. A separate
diagnostic build ignored occlusion to exercise drawing for the same
duration. The latter drew 208 times after the first minute. The screen
was unavailable for visual confirmation.

| Process footprint in MiB | Hidden | Drawing under occlusion |
| --- | ---: | ---: |
| Desktop | 46.92 to 47.00 | 57.34 to 57.67 |
| Construct | 35.88 to 37.38 | 34.42 to 36.03 |
| Satellite | 34.72 to 35.33 | 34.20 to 34.67 |

Two earlier builds ran for three hours and 135 minutes. A host outage
from 03:25 to 03:33 local time ended the desktop session. Both processes
continued reporting draws, but window visibility afterwards is unknown.
Using only the last 136 and 126 minutes respectively, the desktop grew
from 68.52 to 78.30 MiB and from 63.27 to 72.47 MiB. The second build
woke on client input and reused database handles for scheduled jobs.
Desktop interrupt wakes fell from 40.65 to 4.77 per second and Construct
CPU from 12.59 to 1.56 ms per second. The Construct grew from 36.50 to
36.85 MiB and 36.46 to 40.36 MiB respectively. The two builds differ in
other ways too.

The desktop now drains a macOS autorelease pool each turn. A separate
90-minute instrumented run with that change and only the two startup
draws went from 45.17 to 45.45 MiB. Neither 52.5-minute run drew or
reported a descriptor wake during the last 30 seconds of idle. They
recorded 120 and 115 interrupt wakes and used 34 and 42 ms of desktop
CPU. The live window retains a 250 ms fallback for sources that cannot
signal the client descriptor. These samples cannot establish day-long
memory behaviour or battery use.

At `0a16dfff0` an eight-minute hidden idle interval after four minutes of
activity recorded zero draws and client descriptor wakes. The desktop
used 589 ms CPU, recorded 1,847 interrupt wakes and stayed at 45.86 MiB.
The Construct ended at 20.92 MiB and satellite at 27.27 MiB. Their
footprints changed by −0.47 and +0.02 MiB over those eight minutes.

### Does the Construct keep memory per turn?

Use `scripts/blood-speed.py --blood-only --only fleet --runs 1 --repeat 59`
to run 2,400 local turns. Compare the `after burst` rows for each role.
In a release run without pauses between bursts, five-burst medians went
from 23.19 to 21.38 MiB for the Construct and 31.91 to 32.02 MiB for
the satellite. A footprint can fall as the allocator releases pages.

Three simultaneous release fleets at `0a16dfff0` had identical shell
and 40 thread subscriptions. Every six seconds one ran 40 local turns
on the same threads, another opened and closed 40 additional shell
clients in sequence and the third stayed idle. Each cell is Construct
and satellite footprint in MiB, sampled at the end of the interval.

| Elapsed | Turns or connections | Local turns | New clients | Idle |
| --- | ---: | ---: | ---: | ---: |
| 1 min | 400 | 23.69 / 30.03 | 18.99 / 27.10 | 20.60 / 27.69 |
| 2 min | 800 | 23.13 / 30.27 | 19.13 / 27.11 | 20.53 / 27.70 |
| 3 min | 1,200 | 23.25 / 30.56 | 20.38 / 27.11 | 20.60 / 27.72 |
| 4 min | 1,600 | 23.47 / 30.72 | 20.38 / 27.11 | 20.60 / 27.72 |
| 5 min | 2,000 | 23.03 / 30.92 | 20.38 / 27.13 | 20.64 / 27.72 |
| 6 min | 2,400 | 23.53 / 31.19 | 20.38 / 27.14 | 20.64 / 27.72 |

The Construct stayed within a narrow range under repeated turns.
The new-client run levelled off after three minutes. In another run,
100 simultaneous shell clients raised the Construct from 21.66 to
22.99 MiB. It fell to 19.44 MiB within 40 seconds of disconnect.
The satellite grew about 1.2 MiB over the last 2,000 paced turns.
That trend did not recur in the unpaced run.

To separate live objects from those pages, two instrumented runs took
allocation snapshots after 120 and 1,600 turns. Both reported 748 live
Blood allocations on the Construct with no dropped samples. Their total
grew from 540,242 to 541,354 bytes. The largest positive difference was
1,040 bytes in buffer reserve. The satellite retained 3,045 blocks in
both runs, up 58,504 bytes, mostly deque storage.

A separate 3,200-turn build enabled SQLite memory counters. After the
first ten seconds, ten-second medians for SQLite on the Construct
ranged from 6.88 to 7.37 MiB. All native allocations in use, including
profiling overhead, ranged from 54.69 to 55.53 MiB on the same basis.
These measurements support cache warmup over steady retention per turn.
They do not rule out growth over time or when creating new threads.

## Earlier measurements on 29 December 2026

These are local observations on a shared Mac during the port, through the
event batching change a07c02753. The programs were built at different points
in the wave. Use fresh paired runs to assess later changes. Each entry below
is the median of five runs unless stated otherwise.

### From an edit to the screen

| Development loop | Blood | Rust |
| --- | ---: | ---: |
| Rebuild CPU seconds | 4.14 | 7.06 |
| Rebuild and render sidebar CPU seconds | 4.27 (3.92–4.97) | 7.19 (6.73–7.73) |
| Rebuild and render sidebar elapsed seconds | 18.24 (14.79–27.27) | 22.57 (18.37–29.41) |

The CPU ranges separated even though these edits ran in separate groups at
different loads. The elapsed ranges overlap. The changed UI package gate
took 59.53 CPU seconds (57.63–69.72). With stable output paths the two
unchanged builds together took 0.62–0.71 CPU seconds across three warm
repeats. That excludes lint, checks and tests.

### Desktop launch and scenes

| Process start through PNG | Blood CPU ms | Rust CPU ms | Blood peak MiB | Rust peak MiB |
| --- | ---: | ---: | ---: | ---: |
| Demo | 93.6 | 98.9 | 241 | 419 |
| Sidebar | 89.6 | 93.5 | 241 | 420 |
| Board | 95.2 | 102.3 | 246 | 420 |
| Multi-file diff | 116.5 | 146.5 | 254 | 438 |
| Single 50,000-line addition | 111.2 | — | 259 | — |

The first three CPU ranges overlap. The multi-file diff took 107–118 ms
in Blood and 137–149 ms in Rust. It retired 1.22 billion instructions in
Blood and 1.78 billion in Rust. Peak footprints include headless rendering
resources. The Rust reference has no matching single-file 50,000-line scene.

With three local satellites and 400 threads, the populated shell through
PNG used 95.4 ms CPU in Blood and 116.8 ms in Rust. Elapsed medians were
260 ms and 214 ms respectively, with overlapping ranges. The Rust script
waits for the first visible project and includes extra frames. In separate
Blood window runs, the first populated draw took 168 ms CPU (155–185) and
213 ms elapsed (203–336). That measures launch with running roles and a
warm filesystem. It does not include starting the roles or waiting for
the display to present the frame.

### Transcript

The first rendered Blood transcript including fixture setup took 64.0 ms
of process CPU (63.0–76.1). The table gives medians of per-run percentiles
in milliseconds. No headless draws occurred during 100 idle turns per run.

| Work | p50 | p95 |
| --- | ---: | ---: |
| Scroll | 0.61 | 0.93 |
| Stream 200 KiB of Markdown | 1.82 | 2.24 |
| Drag | 0.38 | 0.49 |
| Resize | 1.07 | 1.40 |
| Type during streaming | 1.60 | 1.79 |
| 40 sidebar title changes | 1.23 | 1.45 |

Opening the sidebar while streaming cost 7.18 ms (6.45–7.41) after keeping
measured text advances across width changes. A previous release profile
showed a roughly 100 ms spike at that transition. In development, reusing
only the matching text and style prefix cut allocations across 200 updates
from 1,233,229 to 40,115. These probes measure Blood alone.

### Release roles before the later optimizations

Five alternating runs per implementation used one local satellite, one
protocol client, 50 projects, 400 threads and 40 OpenCode turns. The client
kept its fleet and setup shell subscriptions. Timings exclude the desktop
and OpenCode subprocess. Values are milliseconds of process CPU.

| Work | Blood | Rust |
| --- | ---: | ---: |
| Construct sends shell | 4.32 | 0.97 |
| Construct opens 512 messages | 2.96 | 0.74 |
| Construct handles 40 renames | 93.3 | 14.9 |
| Satellite handles 40 renames | 41.4 | 22.2 |
| Construct handles 40 turns | 875 (550–1,077) | 68.6 (61–77) |
| Satellite handles 40 turns | 288 (268–300) | 156 (146–160) |
| Construct idle for 10 seconds | 64.1 | 5.0 |
| Satellite idle for 10 seconds | 65.0 | 5.4 |

The difference in role CPU persisted across runs. Elapsed time for all
40 turns overlapped at 2.59–6.67 s for Blood and 2.42–6.35 s for Rust.
Median provider-to-subscriber time across 200 observations per side was
250 ms for Blood and 135 ms for Rust. The observations within a burst
share queues. The wide ranges and changing load make these timings less
reliable than the CPU comparison.

The Construct previously spent 1.36 CPU seconds (1.21–1.59) on the burst
after sharing mirror handles within a refresh. In a development profile,
1,332 of 2,303 main-thread samples in session processing were in the
satellite feed, including 512 opening mirrors and 253 closing them. The
later build includes both shared reads across clients and batches of up
to 64 adjacent events. Other changes landed between measurements, so the
difference cannot be attributed to batching alone.

After the swarm, median Construct and satellite footprints were 31.8 and
36.9 MiB in Blood, 26.7 and 26.1 MiB in Rust. The idle intervals recorded
44 and 234 interrupt wakes in Blood, 52 and 100 in Rust. In a separate
empty-fleet probe with OpenCode, parking competing acceptors reduced the
satellite from 6,643–6,693 wakes per ten seconds to 126–129 in two warm
intervals. The active subscriptions above add work.

With one local turn and a visible Blood window, the provider word reached
the draw in 91 ms (54–108). Over the following ten idle seconds the window
drew 2–6 times, used 24 ms median CPU and recorded 413 median interrupt
wakes. A separate 30-second trace showed pairs of fleet reports every ten
seconds and six draws. The reports include changing load and machine state.
A three-satellite window run completed all 40 turns. These were loopback
measurements. Physical display latency, a second Mac, a day of memory use
and battery drain remain unmeasured.

## Desktop stack on Apple silicon

The profile reports the size of `App` in bytes. At `7a516f1e2` it was
57,040 bytes. At `c57ef5f56` it was 66,824 bytes. The largest development frames came from several scene
dispatchers each holding multiple optional results of that size. Splitting
those calls in `5a8e43d13` kept the system stack limits unchanged.

| Main thread, bytes touched | Development | Release |
| --- | ---: | ---: |
| Palette before | 5,455,872 | 3,145,728 |
| Palette after | 2,441,216 | 1,556,480 |
| Deep content after | 1,638,400 | 983,040 |
| Two live windows during 40 turns | 1,736,704 | 983,040 |

The live runs touched up to 258,048 and 110,592 bytes respectively on Blood
workers with about 8 MiB available. Small system threads touched at most
61,440 bytes out of 536,576. The main thread had 8,372,224 bytes available.

To reproduce the estimate, use a scratch desktop with an observer sampling
its own task's thread list and stack pointers about every 2 ms. Read each
stack range with `pthread_get_stackaddr_np` and `pthread_get_stacksize_np`,
then use `mincore` to count from the top to the lowest resident or paged
out page. Start a fresh process for each scene and build mode. These are
page estimates including startup and observer overhead. Brief threads and
untouched gaps can affect the result.

The scratch scenes added 1,000 nested quotes, 1,000 progressively indented
list lines and 1,000 parent-linked subagents to the transcript, and opened
a second page. The 50,000-line diff included 1,000 opening braces followed
by the body and 1,000 closing braces. Both builds rendered the scenes and
rejected an input of 1,000 nested JSON arrays through `std.json.Value.parse`.
Blood 0.0.26 defaults to depth 128 with a maximum custom value depth of 256.
