# Measuring FTLL on a Mac

Run `scripts/blood-speed.py --window > speed.jsonl` from a clean checkout.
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
  Add the build and edited sidebar times for the edit through PNG. It also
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
  the same threads and model sessions. Compare first and repeat bursts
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

The idle interval starts five seconds after the burst or swarm. It includes
subscriptions, heartbeats and any trailing updates. macOS interrupt wakeups
and package idle wakeups count different events. A zero package count on a
busy Mac says little about battery use. Per-process figures exclude child
processes such as OpenCode. Footprint changes can be negative when the GPU
releases startup resources. For a day of sampling with cumulative counters
every minute, use the following command.

```sh
scripts/blood-speed.py --blood-only --only fleet --runs 1 --window --idle 86400 > soak.jsonl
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
The command flags CPU, instruction, p95, interrupt wakeup and draw counts
when every sample exceeds the previous range. Investigate these warnings
with repeated runs before drawing conclusions.

## Measurements on 29 December 2026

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

### Release roles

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
57,040 bytes. The largest development frames came from several scene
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
