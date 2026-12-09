# FTLL

A native client for coding agents. Run agents from any provider, using any of your subscriptions,
on any of your machines, from one fast, polished app.

FTLL is written in Rust on [Rune](https://github.com/anomalyco/rune), Anomaly's GPU UI framework.
[OpenCode](https://github.com/anomalyco/opencode) is the first agent backend.

> Pre-alpha. You can add a project, start a thread and watch OpenCode's reply stream in; most of
> the rest is to do. [docs/PARITY.md](docs/PARITY.md) tracks parity with T3 Code.

## How it fits together

```text
 FTLL app (Rune: desktop now, web and mobile later)
    │  ftll-client ── ftll-protocol: JSON lines over loopback, SSH or peer-to-peer
    ▼
 ftlld (one per machine)
    ├─ SQLite event log, projects, threads, worktrees
    ├─ MCP server with FTLL's own agent tools
    └─ backends ── opencode serve   (more later: Claude Code, Codex)
```

The app never touches a machine directly. Files, git, terminals and agents all go through that
machine's `ftlld`, so a remote machine works the same as the local one. See
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Repository

```text
apps/desktop          ftll: the macOS, Windows and Linux app (a thin Rune host)
apps/daemon           ftlld: the per-machine daemon
apps/web              the app on WebGPU, connecting to remote daemons (planned)
apps/mobile           iOS and Android hosts (planned)
apps/www              the website (planned)
crates/ftll-ui        views, state and scenes shared by every host
crates/ftll-client    an app's connection to ftlld and the state it folds
crates/ftll-design    the design system: tokens, dither, motion, fonts, the rune-kit bridge, the gallery
crates/ftll-protocol  messages between apps and ftlld
crates/ftll-backend   the interface agent backends implement
crates/ftll-opencode  OpenCode as a backend
scripts               end-to-end checks
docs                  architecture, plan, parity with T3 Code
```

## Develop

The toolchain is pinned in `rust-toolchain.toml`; rustup installs it on first use.

```sh
cargo build --workspace                         # builds ftll and ftlld side by side
cargo desktop                                   # open the app; it starts ftlld if none is running
cargo desktop -- --snap ftll.png --scene streaming   # render a scene headless (`--list-scenes` names them)
cargo daemon                                    # run ftlld on 127.0.0.1:7420 with `opencode serve`
cargo daemon -- --no-opencode                   # ...without an agent backend
cargo test --workspace
cargo lint
scripts/e2e-first-session.sh                    # a real session against `opencode` 2.x on PATH
```

`ftlld` keeps its data in `~/.ftll` (`FTLL_DATA_DIR` overrides it) and listens on port 7420
(`FTLL_PORT`). It needs `opencode` 2.x on `PATH`. The first build compiles Rune and takes a few
minutes.
