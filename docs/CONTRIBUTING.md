# Contributing

How to build, run and test FTLL, how the repository is laid out, and how a change reaches main.
Read [STYLE.md](STYLE.md) for the code and writing rules, and [ARCHITECTURE.md](ARCHITECTURE.md)
and [COMMANDER.md](COMMANDER.md) before structural changes.

FTLL is experimental and moves fast. No licence is granted (see the
[README](../README.md#licence)).

## Set up

- **Rust.** The toolchain is pinned in `rust-toolchain.toml` to match Rune's; rustup installs it
  on first use. The first build compiles Rune and takes a few minutes.
- **OpenCode 2.4.6** on `PATH` for real agent runs: `npm install --global @opencode/cli@2.4.6`.
- **macOS** for the app. Constructs and satellites also build and run on Linux.

## Build and run

```sh
cargo build --workspace                              # builds ftll-desktop and ftll side by side
cargo desktop                                        # open the app; it starts `ftll up` if nothing is running
cargo desktop -- --snap ftll.png --scene streaming   # render a scene headless (`--list-scenes` names them)
cargo ftll up                                        # this machine's FTLL: construct on 127.0.0.1:7420, its satellite and `opencode serve`
cargo ftll up --no-opencode                          # ...without an agent backend
scripts/bundle-macos.sh                              # build target/bundle/FTLL.app (release)
scripts/bundle-macos.sh --check                      # ...and check it starts its own `ftll up`
```

Never point a development build at your real FTLL. Give every run a throwaway data folder and
the file keychain: `FTLL_DATA_DIR=/tmp/ftll-dev FTLL_KEYCHAIN=file cargo ftll up`.

`ftll up` keeps its data in `~/.ftll/commander` and `~/.ftll/satellite` (`FTLL_DATA_DIR` moves the
parent) and listens on port 7420 (`FTLL_PORT`): TCP for apps on this machine, UDP for iroh, and
7421 for its relay.

### More than one machine

```sh
cargo ftll construct --port 7421                # a construct alone (data in ~/.ftll/commander)
cargo ftll satellite --commander 127.0.0.1:7421 # a satellite on this machine that dials it (local token)
cargo ftll construct --listen lan               # take other machines' links over iroh
cargo ftll construct --relay commander          # never use n0's relays (default auto: n0 only when unreachable)
cargo ftll pair                                 # on the construct: a one-time link and QR
cargo ftll join 'ftll://…'                      # on the other machine: pair it, then `ftll satellite`
cargo ftll devices                              # list, approve or revoke paired machines and apps
cargo ftll machines                             # the machines, and whether each link is direct, LAN or relayed
```

[HEADLESS.md](HEADLESS.md) sets up a construct or satellite with no screen, and a Mac that only
connects to one.

A machine paired over iroh holds one QUIC connection to the construct that keeps every path it
finds: direct, on the LAN, and through the construct's own relay. When the direct path dies the
connection moves to the relay and back without reconnecting, so nothing is resent.

### Accounts, setup and tools from the terminal

```sh
ftll accounts add-key anthropic                 # the key typed unseen, or piped on stdin
your-key-command | ftll accounts add-endpoint gateway --base-url https://… --models model-a,model-b
ftll accounts list
cargo ftll loadout import --dry-run             # what agent setups this machine has (Claude Code, OpenCode, Codex, Cursor)
cargo ftll loadout new base && cargo ftll loadout add base skill ~/.claude/skills/pdf
cargo ftll loadout assign base --global         # every machine gets it; `ftll loadout status` shows drift
cargo ftll secret set GITHUB_TOKEN              # stored encrypted on the construct; reference it as secret:GITHUB_TOKEN
cargo ftll mcp executor install                 # run Executor (pinned) on the construct
cargo ftll mcp add github --url https://api.githubcopilot.com/mcp --header 'Authorization=Bearer {secret:GITHUB_TOKEN}'
cargo ftll mcp to-executor github               # agents reach it through the one `executor` server
cargo ftll pair --agent claude                  # FTLL's own tools for Claude Code, Codex or a script (MCP.md)
cargo ftll mcp serve --agent claude             # ...as an MCP server on stdio; `ftll call TOOL '{json}'`, `ftll tools`
cargo ftll trace summary --since 2h             # local run and tool timings, failures and interruptions
cargo ftll doctor                               # check OpenCode, the service, the port, store integrity and FTLL.app
ftll path install                               # the `ftll` command in your terminal
ftll service install                            # run `ftll up` from login (launchd or a systemd user unit)
ftll service status | logs -f | uninstall       # ...and look after it (`--role commander|satellite`, `--label`)
```

To diagnose one of several installations, set `FTLL_DOCTOR_LABEL` to the service label
and, on macOS, `FTLL_DOCTOR_APP` to the app bundle path. These replace automatic service
and bundle discovery for both `ftll doctor` and the satellite's Diagnostics page.
`--label` overrides the service label. `--app` checks an additional bundle.

## Test

```sh
cargo fmt --all
scripts/check.sh                                # format, lint, build and test what changed
scripts/check.sh --full                         # the same over the whole workspace
cargo test -p <crate> --test it <module>::      # one integration-test module
```

Run `scripts/check.sh` before you call work done. It tests every crate the change can reach
through the dependency graph ([CHECKS.md](CHECKS.md)). The hourly main check runs the full
workspace locally on macOS.

- **One integration-test binary per crate**: `tests/it/main.rs`, with a module per subject in
  `tests/it/<module>.rs`. Never add a file directly under `tests/`: each one is another binary
  that links the whole crate graph.
- **A few high-value tests** over many tiny ones, at the highest level that's still fast and
  deterministic. Simulation, race, crash and end-to-end tests stay.
- **No sleeps.** Wait on an event or a condition, with a generous limit (60 s) only a real hang
  reaches.
- **UI changes**: check them with `--snap` in dark and light, and test behaviour with
  `rune::Runtime` (see the UI crate's tests). The design audits (contrast, alignment, nothing
  drawn at rest) and the motion gate run in `cargo test`.

### End to end

These run real agents through `ftll up` against `opencode` on `PATH`.

```sh
scripts/e2e-first-session.sh                    # a real session from a fresh data folder
scripts/e2e-approvals.sh                        # approvals, runtime modes and questions
scripts/e2e-composer.sh                         # queue, steer, attachments, /clear, /compact, rewind
scripts/e2e/two-satellites.sh                   # two real satellites behind one construct
scripts/e2e/delegate.sh                         # an agent on one satellite starts a thread on another
scripts/e2e/mcp.sh                              # Claude Code through `ftll mcp serve`
```

`scripts/e2e/` holds the rest, one script per subject.

### Performance budgets

Wall-clock budgets need optimised code and a quiet machine, so they're ignored in debug builds
and run in release, one filter at a time:

```sh
cargo test --release -p ftll-design --test it design::streaming -- --nocapture   # a streaming thread's frame budget
cargo test --release -p ftll-testkit --test it link_latency:: -- --nocapture     # chat p99 under 5 ms beside a 100 MB transfer
cargo test --release -p ftll-commander --test it latency:: -- --nocapture        # the construct adds under 2 ms at p99
cargo test --release -p ftll-ui --lib sidebar:: -- --nocapture                   # sidebar budgets
cargo test --release -p ftll-ui --test it palette:: -- --nocapture               # palette budgets
cargo test --release -p ftll-satellite --test it files::file_search_budget -- --nocapture  # ⌘P over 100,000 files
```

[DESIGN.md](DESIGN.md) §8 lists every budget and the latest measurements.

### Simulations

The deterministic simulations run 2,000 seeds in `cargo test`. Run the long ones in release
(`FTLL_SIM_THREADS` caps the threads):

```sh
FTLL_SIM_SEEDS=50000 FTLL_SIM_THREADS=6 cargo test --release -p ftll-commander --test it mirror_simulation:: -- --nocapture
FTLL_SIM_SEEDS=50000 FTLL_SIM_THREADS=6 cargo test --release -p ftll-commander --test it outbox_simulation:: -- --nocapture
FTLL_SIM_SEEDS=50000 FTLL_SIM_THREADS=6 cargo test --release -p ftll-satellite --test it simulation:: -- --nocapture
```

## How it fits together

```text
 FTLL app (ftll-desktop)
    │  ftll-client ── ftll-link: loopback TCP, or iroh or TLS from another machine
    ▼
 construct (one per fleet; `ftll construct`)   machines, a mirror of every thread, projects,
    │                                          swarms, memory, accounts, loadouts
    │  ftll-link: memory (ftll up), iroh (QUIC by key; the construct runs its own relay),
    │  TCP+TLS on loopback and the LAN, SSH to bootstrap a machine
    ▼
 satellite (one per machine; `ftll satellite`)
    ├─ SQLite event log, threads, checkouts and worktrees
    ├─ the `ftll` MCP server: FTLL's own agent tools, run on the construct
    ├─ the `executor` MCP server: a tunnel to the construct's Executor and its catalog
    └─ backends ── opencode serve
```

The app never touches a machine directly. Files, git, terminals and agents all go through the
protocol, so a remote machine works the same as the local one. The app talks only to the
construct, which routes each command to the satellite that owns the thread and serves every
thread from its mirror, also while that satellite is offline. `ftll up` runs the construct and
this machine's satellite in one process.

## Repository layout

Two stacks sit side by side, each self-contained, under one root:

```text
ftll/
├─ native/        Rust: the FTLL product
│  ├─ apps/       binaries: cli (ftll), desktop (FTLL.app)
│  └─ crates/     libraries: ftll-*
├─ web/           Bun: websites (TypeScript)
│  ├─ apps/site/  the landing page (TanStack Start)
│  ├─ packages/   shared TypeScript, once two apps need it
│  └─ tooling/    tsconfig, oxlint and oxfmt presets
├─ docs/  scripts/  .github/
├─ Cargo.toml     the Cargo workspace, kept at the root
├─ rust-toolchain.toml  rustfmt.toml  .cargo/
├─ mise.toml      Task's pin (Bun's is web/package.json, Rust's rust-toolchain.toml)
└─ Taskfile.yml   one front door: task check, task dev:desktop, task dev:site
```

- **Why `native/`.** Rust and TypeScript don't share an `apps/` folder: each stack's tools glob
  their own tree and never see the other's, so `cargo` never trips over a `package.json` and Bun
  never over a `Cargo.toml`.
- **Why `Cargo.toml` stays at the root.** Every `cargo` command, alias (`cargo desktop`,
  `cargo ftll`, `cargo lint`) and the `target/` folder work from the root as before; only the
  members' paths name `native/`.
- **Branches from before the move** rebase with `git -c merge.directoryRenames=true rebase
  origin/main`, so files they add under `crates/` or `apps/` follow it.

| Path | What it holds |
| --- | --- |
| `native/apps/desktop` | `ftll-desktop`, the app: a thin Rune host |
| `native/apps/cli` | `ftll`, the headless binary: up, satellite, construct, pair, join, service, doctor and more |
| `native/apps/web`, `native/apps/mobile` | Planned hosts |
| `native/crates/ftll-ui` | Views, state and scenes shared by every host |
| `native/crates/ftll-design` | The design system: tokens, type, parts, motion, dither, the gallery |
| `native/crates/ftll-client` | An app's connection to a construct and the state it folds |
| `native/crates/ftll-protocol` | Messages between apps and machines |
| `native/crates/ftll-link` | Machine links: memory, TCP, stdio and iroh transports, framing, reconnect, lanes |
| `native/crates/ftll-commander` | The construct role: machines, mirrors, projects, swarms, loadouts, accounts |
| `native/crates/ftll-satellite` | The satellite role: a machine's projects, threads and agent backends |
| `native/crates/ftll-store` | The event log, its projections and receipts, per-subject migrations |
| `native/crates/ftll-keychain` | Device tokens in the macOS Keychain, the Secret Service, or a private file |
| `native/crates/ftll-secrets` | Secrets kept by reference, and the stores that resolve them |
| `native/crates/ftll-mcp` | FTLL's MCP server: agent tools, their registry, the loopback endpoint, coverage |
| `native/crates/ftll-backend` | The interface agent backends implement |
| `native/crates/ftll-opencode` | OpenCode as a backend |
| `native/crates/ftll-chart` | Agents' charts: the spec, its bounds and layout |
| `native/crates/ftll-visual` | Agents' visuals: HTML made safe and rendered to pictures |
| `native/crates/ftll-webview` | The Artifact Studio's sandboxed system webview |
| `native/crates/ftll-video` | Device mirror decoding |
| `native/crates/ftll-otlp` | OpenTelemetry to a receiver on this machine, only when the user sets one |
| `native/crates/ftll-testkit` | Test helpers: a scripted backend, a test client, a fleet in a process |
| `web/` | The websites, in their own Bun workspace; see [web/AGENTS.md](../web/AGENTS.md) |
| `scripts` | Bundling, end-to-end checks, snapshots and perf runs |
| `docs` | Everything else; see [the index](README.md) |

## Changing FTLL

- **Branch from main** and keep each change to one subject. Maintainers push a checked
  commit directly from the worktree with `git push origin HEAD:refs/heads/main`.
  Use a normal fast-forward push. Contributors without push access can open a pull request.
- **Check the exact code that lands.** Rebase on main, then run `scripts/check.sh`. It runs
  the tests of every crate you changed and every crate that depends on it, and everything when
  you touched shared config. If main advances, rebase and run it again. Never force-push main.
- **Verify UI changes** with local dark and light snapshots, Runtime tests and a disposable
  desktop run. Include the test results in the handoff. Keep screenshots local.
- **A protocol change** bumps `PROTOCOL_VERSION` (STYLE.md has the rule).
- **Commits**: a conventional subject (`feat(ui): …`, `fix(commander): …`) that says what
  changed for the user, in plain words.

## Releases

Releases are tags. CI builds and publishes the app and the `ftll` binaries for macOS and Linux
from a `v*` tag. The release procedure lives in RELEASING.md once the release workflow lands.
