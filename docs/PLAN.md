# Plan

Each milestone ends with something that runs. Feature parity with T3 Code is tracked row by row in
[PARITY.md](PARITY.md).

## M0: Skeleton (done)

- Cargo workspace on a pinned Rune rev.
- `ftll-protocol` with the handshake, ping and event types.
- `ftlld` serving the handshake on loopback, with tests.
- `ftll` desktop window with a machine list, rendered headless in tests.
- `Backend` trait and an OpenCode process supervisor.

## M1: One real session

Done (the spine):

- `ftll-protocol` split by subject: `rpc`, `model`, `command`, `event`, `shell`, `thread`.
- OpenCode 2 backend: password-protected `opencode serve`, session create, prompt, interrupt,
  permission replies, and `/api/event` mapped to turn items with coalesced text deltas.
- SQLite event log in `ftlld` with projections, migrations and command receipts; shell and thread
  subscriptions that replay from a cursor.
- `ftll-client`: reconnect with backoff, resume from cursors, resend unanswered commands, and the
  state fold the UI reads.
- `ftll-ui` by area: add a project (path or native folder picker), threads per project, a streaming
  markdown transcript, a composer with Send and Stop. The desktop app starts `ftlld` when none runs.
- Proof: `scripts/e2e-first-session.sh` streams a reply from a free OpenCode model, restarts `ftlld`,
  and finds the thread again.

Still to do:

- **Stress test**: a 2,000-message session stays smooth. This is the go/no-go for Rune.

## Next units (parallel, one area each)

Each owns its folder from the layout in [ARCHITECTURE.md](ARCHITECTURE.md):

- **Transcript** (`ftll-ui/src/thread`): grouped tool calls with live output, diffs, code blocks,
  virtualized rows.
- **Composer** (`ftll-ui/src/composer`): model picker, attachments, slash commands, queue or steer
  while running.
- **Approvals** (`ftll-ui/src/approvals`, `ftll-satellite` `approvals`): inline approve, always allow, decline; questions; runtime modes.
- **Sidebar** (`ftll-ui/src/sidebar`): rename, archive, delete, status, search.
- **Git** (satellite + protocol `git` module): status, diff, commit, worktrees per thread.
- **Terminal** (satellite + a lane of its own): PTY per thread.
- **Palette and keybindings**, **settings**.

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

- MCP server on the satellite attached to every session (unit C7).
- First tools: ask the user, open a preview, start a parallel thread.

## Later

- Web host (Rune on WebGPU) connecting to remote daemons.
- Mobile hosts.
- Claude Code and Codex as direct backends, if OpenCode can't expose what we need.
