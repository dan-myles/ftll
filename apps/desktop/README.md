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

## Signing in

FTLL talks to your mail provider directly over IMAP and SMTP, with an app
password. There is no FTLL server, no FTLL account, and no OAuth client for
any provider to approve: your mail and your password go between this computer
and your provider and nowhere else.

| Provider | Servers                                              | App password                                                                       |
| -------- | ---------------------------------------------------- | ---------------------------------------------------------------------------------- |
| Gmail    | `imap.gmail.com:993`, `smtp.gmail.com:465`           | Needs 2-Step Verification; [create one](https://myaccount.google.com/apppasswords) |
| iCloud   | `imap.mail.me.com:993`, `smtp.mail.me.com:587`       | Sign-In and Security at [account.apple.com](https://account.apple.com)             |
| Fastmail | `imap.fastmail.com:993`, `smtp.fastmail.com:465`     | Privacy & Security in Fastmail's settings                                          |
| Yahoo    | `imap.mail.yahoo.com:993`, `smtp.mail.yahoo.com:465` | Account Security at Yahoo                                                          |
| Other    | Typed in, with TLS or STARTTLS                       | Whatever the provider offers                                                       |

Signing in checks that both servers accept the password before anything is
kept. Work and school Google accounts can only connect if their admin allows
app passwords, and personal Outlook.com accounts can't connect at all, since
Microsoft turned off password sign-in for them. "Try it with sample mail" loads
a sample mailbox that never leaves your computer.

## Keys

The interface is modal, like a terminal editor: normal mode is the resting
state and keys are commands; insert mode exists only inside a text field.
The statusline shows the mode, where you are, sync and your position; the
command line below it shows `:` and `/` input, what just happened with
`z undo`, and hints. Press `?` for the full list. The essentials:

| Where    | Keys                                                                                                            |
| -------- | --------------------------------------------------------------------------------------------------------------- |
| List     | `j` `k` move · `gg` `G` ends · `C-d` `C-u` half page · `Enter` open · `Tab` other split · `/` search · `x` mark |
| Act      | `e` done · `s` star · `u` unread · `z` undo · `r` reply · `c` compose · `:redo`                                 |
| Thread   | `j` `k` messages · `Enter` `za` fold · `zR` `zM` all · `J` `K` next thread · `h` `Esc` back · `R` reply all     |
| Composer | `Esc` normal · `i` insert · `Tab` next field · `C-Enter` or `ZZ` send · `ZQ` discard                            |
| Anywhere | `:` command line · `Space` or `⌘K` palette · `?` keys · `:theme light` · `:signout` · `:switch`                 |

## How it is put together

```text
src/main       the main process: window, lifecycle, store, sync, IMAP and SMTP
src/preload    the bridge: one typed `invoke` and one `subscribe` for the window
src/renderer   the React app, sandboxed with no Node.js
src/shared     the IPC contract, change events and provider list the processes share
```

The renderer asks main for everything through the channels in
`src/shared/ipc.ts`. Each channel has a zod schema for its input and its
output. Main parses every input before its handler runs, and a channel added to
the contract fails to typecheck until main implements it. The renderer reads
channels through TanStack Query, and main pushes a change event (`threads`,
`sync`, `account`) whenever something it holds changes, so screens refetch
instead of polling.

Speed comes from never waiting on the network:

- **Store** (`src/main/store.ts`). Every screen reads from a SQLite database in
  the app's data folder, through the SQLite built into Electron's Node.js.
  Messages are the source of truth, with where each lives on the server;
  threads are built from them.
- **Changes.** Archive, star and read write to the store at once and queue
  themselves. The renderer updates its cache before main even answers.
- **Sync** (`src/main/sync.ts`). A pass sends queued changes first, then pulls
  the inbox and Sent: the newest 200 messages the first time, afterwards only
  new UIDs, changed flags (only those, with CONDSTORE), and messages that
  left. A connection idles in the inbox, so new mail arrives the moment the
  server announces it; passes also run at start, every five minutes, on
  window focus, and after each change. Offline, changes wait in the queue.
- **Server** (`src/main/imap.ts`, `src/main/smtp.ts`). imapflow and nodemailer.
  "Done" moves mail to the archive folder (Gmail's All Mail, or Archive,
  created when missing). Messages are found by Message-ID, since UIDs change
  when mail moves. Sent mail is filed in Sent unless the provider does that
  itself, as Gmail does.
- **Threads and splits.** Gmail threads and marks importance itself, through its
  IMAP extensions. Elsewhere, replies join their thread by `In-Reply-To` and
  `References`, and mail sent to a list (List-Id, List-Unsubscribe, bulk or
  automatic) goes to Other.
- **Password** (`src/main/keychain.ts`). Stored encrypted by the system keychain
  through `safeStorage`, or readable only by your user where there is no
  keychain.
- **Mail** (`src/main/mime.ts`). mailparser decodes every charset and encoding.
  Message HTML renders in a sandboxed frame that runs no scripts and loads
  nothing remote, so opening a message tells no tracker.

electron-vite builds all three bundles from `electron.vite.config.ts`, and
electron-builder packages them from `electron-builder.config.ts`. Main and
preload bundle their dependencies, so the packaged app ships no
`node_modules` and every package is a devDependency.

## Roadmap

1. **Done.** IMAP and SMTP sign-in with an app password; sync into a local
   store with IMAP IDLE; a modal, vim-like interface on one character grid
   (`j`/`k`, `gg`/`G`, `Enter`, `e` done, `s` star, `u` unread, `x` mark,
   `z` undo, `Tab` next split, `/` search, `c` compose, `?` keys, `:` for
   every command); threads with earlier messages folded (`za`, `zR`, `zM`);
   inline replies and a composer in insert mode, both sent after a
   five-second countdown in the command line; a `Space`/`⌘K` palette with
   commands and threads; `:theme dark` or `light`.
2. **Next.** Several accounts in one inbox, full-text search over the store
   with FTS5, drafts that survive closing the composer, a Sent view, `#` to
   delete, a choice to load a message's remote images, attachments, and a
   virtualized list for large inboxes.
3. **Later.** Snooze, send later, more split inboxes, and notifications.
