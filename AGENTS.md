# FTLL

A native coding-agent client in Rust on Rune, built around a commander machine. Read
[docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) for the layout and commands,
[docs/STYLE.md](docs/STYLE.md) for the code and writing style, and
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [docs/COMMANDER.md](docs/COMMANDER.md) before
structural changes. [docs/README.md](docs/README.md) indexes every doc.

## Commands

```sh
scripts/check.sh           # format, lint, build and test what changed (docs/CHECKS.md)
scripts/check.sh --full    # the same over the whole workspace
cargo test --workspace     # all tests, including headless UI tests
cargo lint                 # clippy, warnings are errors
cargo fmt --all
cargo desktop -- --snap ftll.png --scene demo   # look at the UI without a window
cargo ftll up                                   # run this machine's FTLL on 127.0.0.1:7420
```

Run `cargo fmt --all`, then `scripts/check.sh`, before calling work done.

## Rules

- `web/` is a separate Bun workspace with its own rules in [web/AGENTS.md](web/AGENTS.md). Nothing in
  `native/` depends on it.

- Dependencies point down: hosts → `ftll-ui` → `ftll-client` → `ftll-protocol`; `native/apps/cli` → roles
  (`ftll-satellite`, `ftll-commander`) → `ftll-store`, `ftll-mcp`; `ftll-satellite` → backends →
  `ftll-backend`.
  `ftll-ui` never depends on a role or a backend.
- The commander never depends on a backend crate.
- The UI never touches the machine: no filesystem, git or process calls in `ftll-ui` or `native/apps/desktop`.
  Ask the commander through the protocol. `ftll-client` is the only app-side crate that reaches a
  machine (connecting, and starting the local `ftll up`).
- A hub or captain tool resolves its caller from the link, never from arguments.
- Migrations belong to a subject (`ftll_store::Subject`). A step on main never changes; add one.
- Hosts in `native/apps/` stay thin; app logic goes in `ftll-ui`.
- Changing a message in `ftll-protocol` is a protocol change: bump `PROTOCOL_VERSION` if old clients
  or daemons would misread it.
- A feature only one backend has goes behind a `Capabilities` flag, not a new trait method.
- One subject per crate, named `ftll-<subject>` under `native/crates/`. No catch-all crates.
- Rune: change the rev only in `Cargo.toml`, every `[patch.crates-io]` entry with it, in its own commit.
- UI changes: check them with `--snap` and test behavior with `rune::Runtime` (see `native/crates/ftll-ui`).
- Workspace dependencies only: add versions to the root `[workspace.dependencies]`, then
  `dep.workspace = true` in the crate.
- No `unsafe`: the only unsafe is ftll-video's VideoToolbox FFI (`native/crates/ftll-video/src/vt.rs`).

## Tests and build time

- One integration-test binary per crate: `tests/it/main.rs`, with a module per subject in
  `tests/it/<module>.rs`. Never add a file directly under `tests/`; each one is another binary
  that links the whole crate graph. Run one module with `cargo test -p <crate> --test it <module>::`.
  A test that starts this binary as a child picks its entry with `--exact <module>::<name>`; an
  entry several modules share goes in `main.rs`.
- Prefer a few high-value tests over many tiny ones. Test behaviour at the highest level that is
  still fast and deterministic, and don't repeat an assertion another test already makes.
- Wall-clock budgets run in release only:
  `#[cfg_attr(debug_assertions, ignore = "wall-clock budget, release only: <command>")]`.
- No sleeps in tests. Wait on an event or a condition, and give every wait a generous limit (60 s)
  that only a real hang reaches. Hold a port you reserve until the code under test takes it.
- Simulation, race, crash and e2e tests stay; they are the high-value ones.

## Agent setup

- Repo skills live in `.agents/skills/`; `.claude/skills` is a symlink to it. Don't duplicate skills.
- `.mcp.json` and `.codex/config.toml` list the same MCP servers; keep them in sync.
