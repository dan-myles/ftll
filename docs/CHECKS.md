# Rust checks

Run `scripts/check.sh` or `task check:native` for the whole workspace. To run individual
steps, name them in order, for example `scripts/check.sh fmt lint`.

- `fmt` checks formatting with rustfmt.
- `lint` runs `scripts/slop-check.sh`, cargo-machete and Clippy with warnings as errors.
- `build` builds all targets.
- `test` runs the workspace tests and doctests. Cargo finishes the other suites if one fails.

Build jobs and test threads default to four each. Set `CARGO_BUILD_JOBS` or `RUST_TEST_THREADS`
to change them.

On macOS the complete run prunes old incremental state above 16 GiB and unused dependency
outputs above 24 GiB. Set `FTLL_CHECK_INCREMENTAL_GB` and `FTLL_CHECK_DEPS_GB` to change those
limits. Both caches keep the last ten minutes of work. `FTLL_CHECK_DEPS_GRACE_MIN` adjusts
that window for dependency outputs.

## Faster UI rebuilds in development (2026-12-18)

Building `ftll-ui` at opt-level 0 in dev cut rebuild time for a one-line sidebar edit by 78%.
Cargo's timing report put most of the saving in UI code generation, down from 11.89 s to
0.59 s. Release builds are unchanged.

Each row compares one change against its own warm baseline on the shared Mac with four jobs.
Times are medians in seconds, before → after. Each run changed one literal, timed
`cargo build --workspace --all-targets --locked --timings` and then workspace Clippy, restored
the literal and rebuilt before the next run. Runs per side exclude the restorations.

| Trial | One-line edit | Runs per side | Build (s) | Clippy (s) |
| --- | --- | ---: | ---: | ---: |
| **`ftll-ui` level 1 → 0** | Sidebar gap | 5 | **14.405 → 3.107** | 2.001 → 2.024 |
| `ftll-design` level 1 → 0, UI at 0 | PR badge dot size | 10 | 7.450 → 7.145 | 3.804 → 4.006 |
| Same design change | Sidebar gap | 10 | 3.090 → 3.351 | 1.977 → 2.023 |
| Spanish labels in a separate crate | Sidebar gap | 5 | 16.260 → 16.352 | 2.316 → 2.280 |
| 512 UI codegen units | Sidebar gap | 10 | 14.596 → 14.758 | 2.197 → 2.220 |
| 1,024 UI codegen units | Sidebar gap | 5 | 14.405 → 14.953 | 2.001 → 2.120 |
| Generic sharing off | Sidebar gap | 5 | 14.405 → 17.673 | 2.001 → 2.291 |
| Generic sharing on | Sidebar gap | 5 | 14.405 → 14.631 | 2.001 → 2.029 |
| Fleet tests in `ftll-testkit` | Satellite input queue | 18 | 6.607 → 6.088 | 4.429 → 4.100 |
| Same test move | Protocol list limit | 3 | 54.909 → 58.323 | 11.357 → 13.704 |

We kept only the first change. Build times were 14.37–14.45 s at level 1 and
3.06–3.57 s at level 0. For `ftll-design`, the badge edit got slower in one block of five
and faster in the other. The fleet test move lost its gain on rebase. Generic sharing used
an unstable compiler flag for measurement only.

The old sidebar timing test is gone. With the virtual list of 500 threads, the fastest
of 20 warm view builds went from 0.023 to 0.029 ms, far below the old 2.2 ms CI result.
Across five runs, median index rebuild time rose from 0.220 to 0.460 ms and scrolling from
0.372 to 0.405 ms. Both fit within the 8.33 ms available at 120 Hz.

For motion, run `FTLL_CANVAS_METER=1 cargo desktop -- --scene canvas-composed --fps 120 --frames 481`.
The canvas meter counts frame requests. Rune reports CPU time. Across three runs per profile,
median p99 for the composed canvas was 0.48 ms at both levels. The 6,000-grain stress scene
(`canvas-grains`) exceeded 8.33 ms at both levels in dev. At 60 Hz, neither profile missed
the 16.67 ms CPU budget after the first frame.

## Bazel, measured and not adopted (2026-12-18)

The checks stay on Cargo. Bazel 9.3.3 with rules_rust 0.75.0 built the whole workspace, including
the desktop app, from `crate.from_cargo` over Cargo.toml and Cargo.lock. It was slower on every
edit case, so it doesn't replace Cargo.

The setup used Bazel's defaults, with no disk or remote cache and no pipelined compilation. It
matched Cargo's dev profile at the time. Dependencies used opt-level 2 with line tables.
`ftll-ui`, `ftll-design` and `ftll-store` used level 1 with debug assertions and unpacked debug info. Both
tools ran with 4 jobs on the shared Mac. Times are medians of 3 runs in seconds, with the range
in brackets. A build is `cargo build --workspace --all-targets` or `bazel build //...`. Clippy
is the `scripts/check.sh` clippy command, or the rules_rust clippy aspect.

| Case | Cargo build | Bazel build | Cargo clippy | Bazel clippy |
| --- | --- | --- | --- | --- |
| No-op rebuild | 0.4 [0.4–0.6] | 0.9 [0.8–0.9] | 0.4 [0.4–0.4] | 0.9 [0.8–0.9] |
| One line in `ftll-ui` | 10.3 [10.2–10.4] | 41.0 [39.7–42.2] | 2.2 [2.2–3.2] | 8.0 [6.9–9.1] |
| One line in `ftll-protocol` | 17.7 [15.5–18.1] | 109.6 [102.3–147.3] | 9.8 [9.0–10.4] | 28.0 [26.8–29.3] |
| One line in `ftll-satellite` | 5.8 [5.7–6.1] | 78.4 [52.9–100.0] | 3.7 [3.6–3.7] | 15.9 [13.2–17.5] |
| Fresh worktree | 557.4 [519.9–559.2] | 342.0 [336.0–348.1] | 65.2 [63.3–75.6] | 29.3 [28.9–29.8] |
| Clean build | 519.8 [517.3–527.7] | 365.5 [334.2–545.8] | 138.5 [137.4–139.0] | 371.3 [362.0–416.2] |

Load averages were 7 to 12 during the Cargo runs and 10 to 33 during the Bazel runs. Clippy in
the fresh-worktree row ran after that worktree's build. In the clean-build row it ran from an
empty output.

What decides it:

- **No incremental compilation.** Bazel recompiles a changed crate from scratch. A one-line
  `ftll-ui` edit spent 43.3 s in one `rustc` action for the library, and as long again for its
  test binary. Cargo did the whole edit in 10 s. Every edit case pays this on each crate it
  reaches.
- **Cold builds are faster.** Bazel finished a clean build in about 30% less time and a fresh
  worktree in about 39% less. It doesn't pay Cargo's incremental bookkeeping on a cold build.
  That alone doesn't repay the edit cases, which are most check runs.
- **Clippy waits for full builds.** Without pipelining, the clippy aspect needs every
  dependency's `rlib`, so a clean clippy run costs a full build.

What a cutover would also need: Rune's `rune-text` includes fonts from the `rune` crate by a
relative path, which needs a patch, because Bazel fetches each crate of the Rune repository on
its own. Four test targets fail under Bazel and pass under Cargo. Three read files through a
compile-time `env!("CARGO_MANIFEST_DIR")`, which under Bazel names a sandbox deleted after the
build. The CLI update test copies the `ftll` binary twice and can't overwrite the read-only first
copy.
