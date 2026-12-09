# FTLL

A native client for coding agents. Run agents from any provider, using any of your subscriptions,
on any of your machines, from one fast, polished app.

FTLL is written in Rust on [Rune](https://github.com/anomalyco/rune), Anomaly's GPU UI framework.
[OpenCode](https://github.com/anomalyco/opencode) is the first agent backend.

> Pre-alpha. You can add a project, start a thread and watch OpenCode's reply stream in; most of
> the rest is to do. [docs/PARITY.md](docs/PARITY.md) tracks parity with T3 Code.

## How it fits together

```text
 FTLL app (ftll-desktop; web and mobile later)
    │  ftll-client ── ftll-link: loopback TCP today
    ▼
 commander (one per fleet; planned)   projects, captains, hub, config, a mirror of every thread
    │  ftll-link: memory (ftll up), TCP+TLS on LAN or Tailscale, SSH stdio
    ▼
 satellite (one per machine; `ftll satellite`)
    ├─ SQLite event log, threads, checkouts and worktrees
    ├─ MCP server with FTLL's own agent tools (planned)
    └─ backends ── opencode serve   (more later: Claude Code, Codex)
```

The app never touches a machine directly. Files, git, terminals and agents all go through the
protocol, so a remote machine works the same as the local one. Today `ftll up` runs only the
satellite and the app talks to it directly; the commander is next. See
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [docs/COMMANDER.md](docs/COMMANDER.md).

## Repository

```text
apps/desktop          ftll-desktop: the macOS, Windows and Linux app (a thin Rune host)
apps/cli              ftll: the headless binary (up, satellite, doctor)
apps/web              the app on WebGPU, connecting to a commander (planned)
apps/mobile           iOS and Android hosts (planned)
apps/www              the website (planned)
crates/ftll-ui        views, state and scenes shared by every host
crates/ftll-client    an app's connection to a machine and the state it folds
crates/ftll-design    the design system: tokens, dither, motion, fonts, the rune-kit bridge, the gallery
crates/ftll-protocol  messages between apps and machines
crates/ftll-link      machine links: transports, symmetric framing, reconnect, lanes
crates/ftll-satellite the satellite role: a machine's projects, threads and agent backends
crates/ftll-store     the event log, its projections and receipts, per-subject migrations
crates/ftll-testkit   test helpers: scripted backend, test client, a Fleet of child ftll processes
crates/ftll-backend   the interface agent backends implement
crates/ftll-opencode  OpenCode as a backend
scripts               end-to-end checks
docs                  architecture, commander plan, design, onboarding, decisions, plan, parity
```

## Develop

The toolchain is pinned in `rust-toolchain.toml`; rustup installs it on first use.

```sh
cargo build --workspace                         # builds ftll-desktop and ftll side by side
cargo desktop                                   # open the app; it starts `ftll up` if nothing is running
cargo desktop -- --snap ftll.png --scene streaming   # render a scene headless (`--list-scenes` names them)
cargo ftll up                                   # run this machine's FTLL on 127.0.0.1:7420 with `opencode serve`
cargo ftll up --no-opencode                     # ...without an agent backend
cargo ftll doctor                               # check OpenCode, the data folder and the port
cargo test --workspace
cargo lint
scripts/e2e-first-session.sh                    # a real session against `opencode` 2.x on PATH
```

`ftll` keeps its data in `~/.ftll` (`FTLL_DATA_DIR` overrides it) and listens on port 7420
(`FTLL_PORT`). It needs `opencode` 2.4.6 on `PATH`. The first build compiles Rune and takes a few
minutes.
