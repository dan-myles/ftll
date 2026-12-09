# Architecture

## Layers

```text
apps/desktop, apps/web, apps/mobile      Rune hosts. No logic of their own.
        │
crates/ftll-ui                           State, views, scenes. Talks only to ftll-protocol.
        │
crates/ftll-protocol                     The contract. Versioned, JSON lines, transport-agnostic.
        │
apps/daemon (ftlld)                      One per machine. Owns everything on that machine.
        │
crates/ftll-backend                      The Backend trait and Capabilities.
        │
crates/ftll-opencode, (later) others     Each drives one agent harness.
```

Dependencies point down only. Hosts depend on `ftll-ui`; `ftll-ui` never depends on the daemon or a
backend; backends never depend on each other.

## Rules that keep multi-machine cheap

1. **The UI never touches the machine.** No `std::fs`, git or process calls in `ftll-ui` or the hosts.
   Everything goes through `ftlld`, including on the local machine.
2. **The protocol assumes a network.** Every connection starts with a version handshake. Events carry a
   `Seq` from the daemon's log, and clients resume from the last one they saw.
3. **A daemon is an environment.** Projects, threads and accounts belong to one machine. The UI merges
   many daemons into one view.
4. **Bulk data gets its own stream.** Terminals and large diffs must not hold up chat events.

## Daemon

`ftlld` will own:

- **Event log** (SQLite): every backend event, normalized to `ftll_protocol::Event`, appended with a
  `Seq`. The UI's state is a fold over the log, which gives reconnect, scrollback and multi-window sync.
- **Projects, threads, worktrees**: FTLL's own model, above any backend.
- **Backends**: one `opencode serve` per account profile, supervised by the daemon.
- **MCP server**: FTLL's agent-facing tools (open a preview, ask the user, start a parallel thread),
  attached to every session. Every backend speaks MCP, so a tool written once works everywhere.

## Where a feature goes

| The feature... | Put it in |
| --- | --- |
| needs no agent (worktrees, PRs, usage, costs) | `ftlld` |
| should be callable by the agent | FTLL's MCP server in `ftlld` |
| exists in only one harness | that backend crate, behind a `Capabilities` flag |
| is purely visual | `ftll-ui` |

## Accounts

OpenCode stores several credentials per provider and switches with `credential.activate`. Claude
subscriptions use Claude Code logins: one `CLAUDE_CONFIG_DIR` per account, listed in the
`claude-agent` provider's `configDir`. FTLL lists one folder at a time so switching stays the user's
choice. Automatic rotation across accounts to dodge limits is off by default and opt-in per provider.

## Connecting machines

1. **Loopback**: the app and `ftlld` on one machine.
2. **SSH**: the app starts `ftlld` on a remote host and tunnels to it.
3. **Peer-to-peer** ([iroh](https://github.com/n0-computer/iroh)): dial a daemon by its key, with NAT
   traversal and relay fallback. Pairing by QR code or pasted key.

Hosted services (`services/`) are only for what can't be peer-to-peer: push notifications, account
sync, and our own relays.

## Rune

Rune is pre-release and git-only. The rev is pinned once in `Cargo.toml` and must match every
`[patch.crates-io]` entry. Bump it on purpose, in its own commit, with the toolchain in
`rust-toolchain.toml` when Rune's changes.
