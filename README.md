# FTLL

A native client for coding agents. Run agents from any provider, using any of your subscriptions,
on any of your machines, from one fast, polished app.

FTLL is written in Rust on [Rune](https://github.com/anomalyco/rune), Anomaly's GPU UI framework.
[OpenCode](https://github.com/anomalyco/opencode) is the first agent backend.

> Pre-alpha. The layout and the contracts are in place; most features are not.

## How it fits together

```text
 FTLL app (Rune: desktop now, web and mobile later)
    │  ftll-protocol: JSON lines over loopback, SSH or peer-to-peer
    ▼
 ftlld (one per machine)
    ├─ event log, projects, threads, worktrees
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
crates/ftll-protocol  messages between apps and ftlld
crates/ftll-backend   the interface agent backends implement
crates/ftll-opencode  OpenCode as a backend
services              hosted services, when we need them: relay, push, accounts
docs                  architecture and plan
```

## Develop

The toolchain is pinned in `rust-toolchain.toml`; rustup installs it on first use.

```sh
cargo desktop                                   # open the app
cargo desktop -- --snap ftll.png --scene demo   # render it headless to a PNG
cargo daemon                                    # run ftlld on 127.0.0.1:7420
cargo daemon -- --opencode                      # ...and start `opencode serve` beside it
cargo test --workspace
cargo lint
```

The first build compiles Rune and takes a few minutes.
