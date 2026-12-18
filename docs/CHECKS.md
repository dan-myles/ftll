# Checks

Four checks guard every change to the Rust workspace: format, lint, build and test. One script
runs them:

```sh
scripts/check.sh                # all four, for what changed since origin/main
scripts/check.sh test           # one step: fmt, lint, build or test (or several)
scripts/check.sh --full         # the whole workspace (task check:native)
```

Run it through the machine gate on the shared Mac: `/tmp/ftll-wave/gate.sh scripts/check.sh`.
It builds with `CARGO_BUILD_JOBS=4` unless that is set. The hourly main check and the nightly
run the full workspace, and are the backstop for the changed-only mode.

## What "changed" covers

The change is every file that differs from the merge base with `origin/main`, committed or not,
plus untracked files. `FTLL_CHECK_BASE=<rev>` picks another base.

- **fmt** checks the changed `.rs` files with `rustfmt`, since formatting is per file.
- **lint** runs `scripts/slop-check.sh`, `cargo machete` and clippy over the whole workspace.
  Cargo rechecks only the crates whose inputs changed, so the whole workspace costs no more than
  the affected crates, and features unify exactly as in `--full`.
- **build** builds every target of the workspace, by the same rule.
- **test** runs every test binary and doctest of the crates the change can break.
  `scripts/affected.py` selects them from the dependency graph:
  1. the crate that holds each changed file;
  2. any crate whose sources read a changed path through a literal `include_str!`,
     `include_bytes!` or `CARGO_MANIFEST_DIR` join (ftll-design reads ftll-visual's tokens, and
     ftll-cli and ftll-webview read `docs/examples/studio-board.html`);
  3. every crate that depends on one of those through normal, dev or build dependencies,
     transitively.

  A change to shared config runs the full checks. Shared config means `Cargo.lock`, any
  `Cargo.toml`, `.cargo/`, the toolchain, `rustfmt.toml` or these scripts. So does a new source
  that joins off the repo root and isn't listed in `ROOT_READS`.

  The step is `cargo test --workspace --tests` with `scripts/check.sh --runner` as Cargo's test
  runner, which skips binaries of crates outside the selection. Cargo still sets every test's
  environment and folder (one test needs rustup's `RUSTUP_HOME`, which Cargo passes on), and
  features unify over the workspace as in `--full`. `cargo test -p` would unify them over the
  selected crates only, and rebuild dependencies for every new selection: 341 s the first time
  for `-p ftll-ui -p ftll-design -p ftll-desktop`. The runner starts the selected binaries side
  by side, and the check waits for each one, prints its result and fails if any failed. Lint runs
  while they do: the order is fmt, build, tests started, lint, test results. Doctests run in
  `--full` only; the workspace has none that runs, and `cargo test --doc -p` built the selected
  crates again with their own features (53 to 226 s after a rebase).

## Tiers

The changed-only check is the fast tier: it sets `FTLL_CHECK_TIER=fast`, and the costliest
ftll-ui tests then check a sample. Plain `cargo test`, `--full`, the hourly check and the nightly
are the full tier and check everything.

| Test | Fast tier | Full tier |
| --- | --- | --- |
| the three scene gates in `tests/it/design.rs`, the four motion gates in `src/motion/tests.rs` | every 16th scene or moment | every one |
| `git::tests::scrolling_a_20k_line_diff_stays_within_the_frame_budget` (debug) | 60 frames per speed | 600 |
| `thread::timeline::tests::partial_rebuilds_match_full_ones_over_random_live_runs` | seeds 0..8 | 0..40 |
| the default-on simulations in `ftll-satellite` and `ftll-commander` (`ftll_testkit::tier`) | a tenth of each default seed count | every seed |

An explicit `FTLL_SIM_SEEDS` always wins, and the 50k sweep is unchanged. A one-line satellite
change checks in 215 s instead of 1,039 s (one run each, load 17 to 19).

Every assertion runs in both tiers, except two counts that only hold over every scene: at least
10 still and 1 live scene at rest, and the panel docking in more than 10 scenes.

A test that reads another crate's files at run time must name the path as a literal joined to
`CARGO_MANIFEST_DIR`, or `scripts/affected.py` can't see it.

## Timings

The shared Mac, warm, `CARGO_BUILD_JOBS=4`, `RUST_TEST_THREADS=4`, load 7 to 13. The median of
3 runs, in seconds. The change is one line in a crate's `lib.rs`. "Before" is what workers ran:
`cargo fmt --all --check`, `cargo lint`, then `cargo test -p ftll-ui -p ftll-design -p
ftll-desktop` for a UI change and `cargo test --workspace` otherwise.

| Change | Step | Before | `scripts/check.sh` |
| --- | --- | ---: | ---: |
| none | fmt | 3.0 | 0.3 |
| none | lint | 0.8 | 1.3 |
| none | build | 0.5 | 0.7 |
| none | test | 124.0 | 0.3 |
| none | **total** | **128** | **2.6** |
| ftll-ui | fmt | 3.2 | 1.6 |
| ftll-ui | lint | 3.2 | 3.5 |
| ftll-ui | build | 3.8 | 4.2 |
| ftll-ui | test | 131.2 | 132.2 |
| ftll-ui | **total** | **141** | **142** |
| ftll-protocol | fmt | 3.0 | 0.4 |
| ftll-protocol | lint | 10.1 | 36.4 * |
| ftll-protocol | build | 17.9 | 153.4 * |
| ftll-protocol | test | 1656 † | 1653 * |

\* One run, right after deleting the incremental state (22 GB), so lint and build rebuilt
cold. Not comparable yet. † The hourly run's `cargo test --workspace` (21:07 to 21:35 UTC).

The first `-p` build in "before" took 341 s (features unified over three crates); later runs
reuse it. The test step was measured with an earlier runner that started test binaries itself;
the current one has Cargo start them (see above) and runs the same binaries.

So far the gain is a change that needs no tests (docs, web, other crates' leaves), and correct
selection: the 3 to 16 crates a change can reach instead of a hand-picked list. An ftll-ui
change is still about 140 s, all of it ftll-ui's own tests (next section).

## Research (X1, 2026-12-16)

- **Joggernaut** (usejog.com/docs/joggernaut, /slow, /cache; github.com/usejog/joggernaut):
  measure medians over comparable runs in the same cache state, warm against warm; work only on
  the critical path; a cache key must cover toolchain, flags and platform, and a cache must be
  timed against a plain rebuild because it can lose; rank slow tests from the runner's per-test
  report. Its skills target GitHub Actions and never select tests before a merge. Here the
  hourly full run is the merge backstop, so local checks select from the graph.
- **kache** (github.com/kunobi-ninja/kache, v2.5.1): a `RUSTC_WRAPPER` with a content-addressed
  local store that clones (APFS copy-on-write) build units into each worktree's `target/`,
  including bins, test binaries and proc-macros, with a size cap (`local_max_size`). It helps
  cold builds in new worktrees, not the warm rebuild of the crate being edited, which here takes
  3 to 4 s already. `kache init` edits `~/.cargo/config.toml` and shell files, installs a login
  service and deletes the `target/` of removed worktrees, so it may only ever run as an env var
  inside a script. Not adopted yet.
- **sccache** can't cache crates that link (bins, test binaries, proc-macros) or incremental
  crates, which is all of a warm check's work here.
- **A shared `CARGO_TARGET_DIR`** saves disk, but Cargo locks the target dir for each build, so
  three workers would queue on one lock, and switching branches invalidates each other's units.
- **cargo-nextest** (0.9.154) runs each test in its own process. Rune loads its fonts once per
  process, so an ftll-ui test that takes 0.03 s under `cargo test` takes 0.3 s under nextest, and
  the ftll-ui run took 168 s against 131 s. Not adopted.
- **Incremental state** is the biggest share of a target dir: 22 GB of 49 GB here, with a 2 GB
  copy of ftll-ui's for each target kind and feature set.

## ftll-ui's tests

`scripts/check.sh` on a one-line ftll-ui change, warm, median of 3, in seconds. The load moved a
lot between tries, so each row gives it (decision log: X1's `decision.tsv`).

| Try | Change | Median | Load |
| --- | --- | ---: | ---: |
| | before (round 2) | 92.1 | 21-29 |
| 1 | doctests in `--full` only | 61.7 | 20-26 |
| 2 | fast tier: every 8th scene | 31.0 | 13-15 |
| 3 | fast tier: diff scroll and timeline seeds | 25.4 | 11-14 |
| 4 | test binaries side by side | 22.9 | 12-16 |
| 5 | lint while the tests run | 18.0 | 24-27 |
| 6 | fast tier: every 16th scene | 16.4 | 18-19 |
| 7 | tests before build (reverted) | 18.7 | 30-32 |

Below, the earlier work that made the gates parallel:

ftll-ui's long tests check every scene, or every common moment, and each runs its scenes over
`RUST_TEST_THREADS` threads with `par_map`. Each scene builds its own runtime and reports its own
findings by name. Median of 3, load 14 to 24, in seconds:

| ftll-ui test binary | Scenes one by one | Over threads |
| --- | ---: | ---: |
| unit tests (607) | 47.6 | 20.7 |
| integration tests (8) | 71.9 | 19.0 |
| **both** | **119** | **42** |

What's left is CPU, not waiting. The four motion tests cost about 240 CPU-seconds over 78 to 222
scenes each, and no scene takes over 2.1 s. Most of it is Rune's motion gate (`motion_gate::check`:
tracks, regions, rasterizing) and Rune's paint, which already build at opt-level 2. All of
ftll-ui's tests take about 420 CPU-seconds, so even 18 idle cores need over 23 s. A faster ftll-ui
check needs a cheaper motion gate in Rune or fewer frames per scene, and the second changes what
the tests cover.

## Disk

Each run ends by keeping the most recently used `FTLL_CHECK_INCREMENTAL_GB` of the target dir's
`debug/incremental` (16 unless set) and deleting older entries. It never deletes one a build
touched in the last 10 minutes. Incremental state is only a cache: a deleted entry makes its
crate's next build slower, nothing else. Without a cap, one unit's incremental state grew from 22
to 37 GB in an hour.

Past `FTLL_CHECK_DEPS_GB` (24 unless set), it also prunes `debug/deps`: it keeps every output the
workspace's build, clippy and test binaries use now, as Cargo lists them (fresh units included,
binaries matched to their copy in `target/debug` by name and size), and anything written in the
last `FTLL_CHECK_DEPS_GRACE_MIN` minutes (10). After a prune with no grace, the build, clippy and
`cargo test --no-run` compiled nothing. Most of `deps` is object files that share their blocks
with the incremental state, so the prune frees old hashes, not those.

## What's left

- A protocol change reaches 16 of 24 crates, including the commander's and the satellite's
  simulations (860 s and 300 s of the hourly run), so it can't reach 15 s without making those
  faster.
- The design gates hold the process's font set while a scene is open, and the 3D fixtures wait
  for their decodes, and lay out every fallback face before the first scene opens (a fallback
  loaded mid-check re-measured other scenes' text). Still open with 6 test threads: the live
  dither count in `ob-connect-asking` runs over (40 to 68 frames in 2 s, up to 16 of 20 checks
  under load). On the extra frames no element changes its label, rect or opacity; only glyphs move
  inside unchanged text, so the same text is measured again partway through the live window. It
  isn't the glyph atlas (skipping glyph `uv` changed nothing) or the wall clock (every scene now
  pins `sidebar.clock`, and the design harness checks it); the trigger is still open. So the fast tier stays at 4 threads.
