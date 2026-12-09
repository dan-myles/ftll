# FTLL

A native coding-agent client in Rust on Rune. Read [README.md](README.md) for the layout and
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) before structural changes.

## Commands

```sh
cargo test --workspace     # all tests, including headless UI tests
cargo lint                 # clippy, warnings are errors
cargo fmt --all
cargo desktop -- --snap ftll.png --scene demo   # look at the UI without a window
```

Run `cargo fmt --all`, `cargo lint` and `cargo test --workspace` before calling work done.

## Rules

- Dependencies point down: hosts → `ftll-ui` → `ftll-client` → `ftll-protocol`; `ftlld` → backends →
  `ftll-backend`. `ftll-ui` never depends on the daemon or a backend.
- The UI never touches the machine: no filesystem, git or process calls in `ftll-ui` or `apps/desktop`.
  Ask `ftlld` through the protocol. `ftll-client` is the only app-side crate that reaches a machine
  (connecting, and starting the local `ftlld`).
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
