# FTLL

A native coding-agent client in Rust on Rune, built around a commander machine. Read
[README.md](README.md) for the layout, and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and
[docs/COMMANDER.md](docs/COMMANDER.md) before structural changes.

## Commands

```sh
cargo test --workspace     # all tests, including headless UI tests
cargo lint                 # clippy, warnings are errors
cargo fmt --all
cargo desktop -- --snap ftll.png --scene demo   # look at the UI without a window
cargo ftll up                                   # run this machine's FTLL on 127.0.0.1:7420
```

Run `cargo fmt --all`, `cargo lint` and `cargo test --workspace` before calling work done.

## Rules

- Dependencies point down: hosts → `ftll-ui` → `ftll-client` → `ftll-protocol`; `apps/cli` → roles
  (`ftll-satellite`, `ftll-commander`) → `ftll-store`, `ftll-mcp`; `ftll-satellite` → backends →
  `ftll-backend`.
  `ftll-ui` never depends on a role or a backend.
- The commander never depends on a backend crate.
- The UI never touches the machine: no filesystem, git or process calls in `ftll-ui` or `apps/desktop`.
  Ask the commander through the protocol. `ftll-client` is the only app-side crate that reaches a
  machine (connecting, and starting the local `ftll up`).
- A hub or captain tool resolves its caller from the link, never from arguments.
- Migrations belong to a subject (`ftll_store::Subject`). A step on main never changes; add one.
- Hosts in `apps/` stay thin; app logic goes in `ftll-ui`.
- Changing a message in `ftll-protocol` is a protocol change: bump `PROTOCOL_VERSION` if old clients
  or daemons would misread it.
- A feature only one backend has goes behind a `Capabilities` flag, not a new trait method.
- One subject per crate, named `ftll-<subject>` under `crates/`. No catch-all crates.
- Rune: change the rev only in `Cargo.toml`, every `[patch.crates-io]` entry with it, in its own commit.
- UI changes: check them with `--snap` and test behavior with `rune::Runtime` (see `crates/ftll-ui`).
- Workspace dependencies only: add versions to the root `[workspace.dependencies]`, then
  `dep.workspace = true` in the crate.

## Agent setup

- Repo skills live in `.agents/skills/`; `.claude/skills` is a symlink to it. Don't duplicate skills.
- `.mcp.json` and `.codex/config.toml` list the same MCP servers; keep them in sync.
