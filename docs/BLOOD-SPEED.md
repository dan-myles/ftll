# Measuring FTLL on a Mac

Run `scripts/blood-speed.py --window > speed.jsonl` from a clean checkout.
Use the workspace Blood toolchain, Cargo and OpenCode 2.4.6. The command builds
release programs with Rune’s `tooling` feature for `--snap` and makes five
runs, alternating which implementation goes
first. Omit `--window` to keep the apps headless. Use `--blood-only` without the
Rust workspace. The first JSON line identifies the revision and options.
Individual samples include system load. The last lines give the median and
range for each metric. Compare like phases on the same Mac. Prefer CPU time,
instructions and counts over elapsed time under load.

Use `--only` to repeat one part and `--runs 1` for a quick investigation.

- `edit` clones HEAD locally, warms the development build, changes one sidebar
  title, checks for the new bytes in the executable, and renders the sidebar.
  Add the build and edited sidebar times for the edit through PNG. It also
  measures the full changed-package check after each Blood edit. Allow room
  for a separate Cargo debug build.
- `scenes` launches each release desktop through a 2× PNG for demo, sidebar,
  board and large diff. Startup includes font loading and PNG encoding. The
  diff scenes have different inputs. Blood renders a 50,000-line addition
  and Rust distributes its changes over multiple files.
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
  `--turns 0` to skip generation.

With `--window`, the Blood desktop also opens a thread, reports the draw
containing the last rename and times one provider word through the first
runner turn displaying it. This includes scheduling the Python reader.
The screen's physical presentation time and a second Mac are outside the
measurement. Keep the window visible and avoid interacting with it.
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

This is a developer measurement, separate from the workspace gate. Retain
the JSON locally and pass `--baseline speed.jsonl` on the next run with the
same window, machine, turn and idle options. The summaries include median changes.
The command flags CPU, instruction, p95, interrupt wakeup and draw counts
when every sample exceeds the previous range. Investigate these warnings
with repeated runs before drawing conclusions.
