# Desktop app

A fast, keyboard-first email client for macOS, Linux and Windows, built with
Electron, React and TanStack Router. It is free and open source, and leaves out
AI features on purpose: the goal is an inbox that never makes you wait.

## Development

```sh
task desktop           # start with hot reload
task desktop:package   # build an installer for this platform into dist/
```

The app talks to no FTLL stack, so neither task needs a stage or AWS
credentials. Electron downloads its binary the first time it runs.

## How it is put together

```text
src/main       the main process: window, lifecycle, and everything with Node.js
src/preload    the bridge: exposes one typed `invoke` to the window
src/renderer   the React app, sandboxed with no Node.js
src/shared     the IPC contract the other three agree on
```

The renderer asks main for everything through the channels in
`src/shared/ipc.ts`. Each channel has a zod schema for its input and its
output. Main parses every input before its handler runs, and a channel added to
the contract fails to typecheck until main implements it. The renderer reads
channels through TanStack Query: a route's loader prefetches
`query("app.info")`, and components read it with `useSuspenseQuery`.

electron-vite builds all three bundles from `electron.vite.config.ts`, and
electron-builder packages them from `electron-builder.config.ts`. Main and
preload bundle their dependencies, so the packaged app ships no
`node_modules` and every package is a devDependency.

## Roadmap

Speed comes from never waiting on the network. Mail syncs into a local
database in the background, every screen reads from that database, and actions
update it at once while a queue sends them to the provider.

1. **Local store.** SQLite in the main process, with full-text search through
   FTS5, behind channels such as `threads.list` and `thread.get`.
2. **Gmail.** A desktop OAuth flow (PKCE with a loopback redirect) against a
   Google Cloud project you own, with tokens encrypted by Electron's
   `safeStorage`. A first sync of recent mail, then incremental sync through
   Gmail's history API.
3. **Inbox.** A virtualized thread list with Superhuman's keys: `j`/`k` to
   move, `e` to archive, `#` to delete, `r` to reply, `⌘K` for a command
   palette.
4. **Reading.** Message HTML in a sandboxed iframe with remote images blocked
   until you allow them.
5. **Writing.** Compose, reply, drafts, and undo send.
6. **Later.** Snooze, send later, split inbox, and IMAP or JMAP for other
   providers.

Gmail's scopes are restricted: publishing an app to everyone requires Google's
paid security assessment. For personal use, put your own OAuth client's
Google Cloud project "In production" without verification. It shows an
"unverified app" warning and allows 100 users, and unlike testing mode its
refresh tokens do not expire after 7 days.
