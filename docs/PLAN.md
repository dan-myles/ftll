# Plan

Each milestone ends with something that runs.

## M0: Skeleton (done)

- Cargo workspace on a pinned Rune rev.
- `ftll-protocol` with the handshake, ping and event types.
- `ftlld` serving the handshake on loopback, with tests.
- `ftll` desktop window with a machine list, rendered headless in tests.
- `Backend` trait and an OpenCode process supervisor.

## M1: One real session

- HTTP client for `opencode serve` (or Anomaly's Rust session crates from `opencode-rune`, if they fit).
- OpenCode backend: start a thread, send, stream events, interrupt, answer permissions.
- SQLite event log in `ftlld`; `Subscribe` replays and follows it.
- `ftll-ui` connects to the local `ftlld` and shows a streaming transcript.
- **Stress test**: a 2,000-message session stays smooth. This is the go/no-go for Rune.

## M2: The parts that show polish

- Diff review with syntax highlighting.
- Worktrees per thread.
- Terminal pane.
- Bundle a pinned `opencode` build instead of using `PATH`.

## M3: Accounts

- Accounts screen over OpenCode's credentials API.
- Claude Code logins as `CLAUDE_CONFIG_DIR` profiles.
- Usage and limits per account.

## M4: More machines

- SSH remotes.
- iroh pairing.
- The UI merges several daemons.

## M5: FTLL's own tools

- MCP server in `ftlld` attached to every session.
- First tools: ask the user, open a preview, start a parallel thread.

## Later

- Web host (Rune on WebGPU) connecting to remote daemons.
- Mobile hosts.
- Claude Code and Codex as direct backends, if OpenCode can't expose what we need.
- `services/`: push notifications, account sync, relays.
