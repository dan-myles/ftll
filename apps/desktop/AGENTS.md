# Desktop App

`apps/desktop` is the Electron email client.
Stack: Electron + electron-vite + React + TanStack Router + TanStack Query + Tailwind CSS + SQLite (`node:sqlite`) + imapflow, nodemailer and mailparser, packaged by electron-builder.

This file extends the root `AGENTS.md`.

## Available Commands

- `bun run typecheck`, `format`, `format:fix`, `lint`, `lint:fix`, `clean`
- Run and package the app through Task: `task desktop` and `task desktop:package`. `bun run build` only bundles into `out/`.

## Processes

- `src/main/` runs in Node.js with Electron's APIs. Anything that touches the disk, the network, credentials, or the OS belongs here.
- `src/preload/` only exposes the bridge. Never add a channel-specific function or expose `ipcRenderer` there.
- `src/renderer/` is a browser page with no Node.js. Never import `electron`, `node:*`, or `#desktop/main/*` from it.
- `src/main/` modules each own one subject: `store.ts` the SQLite database (the only module that touches it), `sync.ts` the passes, their status and the idling connection, `imap.ts` connections and folders, `smtp.ts` sending, `keychain.ts` the app password, `mime.ts` parsing mail, `mail.ts` what the account and mail channels do, `sample.ts` the sample mailbox's data.
- `src/shared/` holds what more than one process imports: the IPC contract (`ipc.ts`), the change events (`events.ts`, kept free of zod so the preload stays tiny) and the known providers (`providers.ts`). It imports neither Electron nor Node.js.
- Main's entry is an ES module, and Electron fires `ready` only after it has finished evaluating: start up from `app.on("ready")`, never a top-level `await app.whenReady()`.

## IPC

- Every request is one entry in `contract` in `src/shared/ipc.ts`, named `subject.operation`, with zod schemas for its input and output. Implement it in the `serve({...})` call in `src/main/index.ts`; the types fail until you do.
- Read channels in the renderer with `query(channel, input)` from `#desktop/renderer/lib/bridge.ts`: prefetch it in the route's `loader` and read it with `useSuspenseQuery`. Call `bridge.invoke` directly only from `useMutation`.
- Main treats every input as untrusted, because the renderer displays mail from strangers.
- Changes a person makes update the cached query in `onMutate` before main answers, then refetch in `onSettled`, as `useChange` does. A key press never waits on main.
- Screens read only from the store; nothing in the renderer waits on the server except signing in and sending. A person's change writes the store and queues itself in `outbox`; sync sends the queue before it pulls, and never overwrites a thread whose changes are still queued.
- When main changes what a screen shows, it calls `notify(topic)` from `main/ipc.ts`; the renderer refetches that topic's queries. A mutation that changes the account sets `account.get` in the cache itself, because main's reply can arrive before its change event.
- The sample mailbox goes through the same store and channels as an IMAP account. Keep it working: it is how the app is tried without an account, and how the UI is tested.

## Security

- No FTLL server ever sees a password or a message: the app talks to the person's provider directly over IMAP and SMTP with an app password. Do not route sign-in or mail through a hosted service.
- The app password lives only in `keychain.ts`'s encrypted file and main's memory. Never send it to the renderer, log it, or store it in the database.
- Connections require TLS: implicit TLS, or STARTTLS that must succeed (`doSTARTTLS`, `requireTLS`). Never fall back to plain text.

- Keep every window `sandbox: true`, `contextIsolation: true`, `nodeIntegration: false`.
- The window never navigates: links open in the default browser. Keep `will-navigate` and the window-open handler denying.
- The built renderer's Content Security Policy comes from the `csp` plugin in `electron.vite.config.ts`. Loosen it only for a named need.
- Render message HTML only through `Body` in the thread view: a `srcdoc` frame whose sandbox never includes `allow-scripts` and whose own policy loads nothing remote. Never put message HTML in the app's own document.
- Main's `will-frame-navigate` handler keeps every frame, message frames included, from navigating; links leave through the window-open handler to the default browser.

## Dependencies

- Main and preload bundle every dependency, so every package is a devDependency and the packaged app ships no `node_modules`. A native module would need an exception; prefer what Electron's Node.js has built in.

## Keyboard

- The app has modes, as a modal editor does. Normal is the resting state: keys are commands. Insert exists only inside a text field (reply, compose, sign in); command inside the `:` and `/` line. The mode comes from where the focus is (`lib/mode.ts`), never from state a screen sets.
- Keys are named in vim notation: `j`, `G`, `?`, `Enter`, `Space`, `C-d` for Ctrl (or ⌘), `S-Tab`, and `g g` or `Z Z` for a sequence. Bind them with `useKeys` from `#desktop/renderer/hooks/use-keys.ts`, which listens on the document through a ref callback that returns its cleanup, never `useEffect`. Plain keys are left to a field a person is typing in; the field handles Escape (leave insert) and Tab itself.
- `useKeys` owns sequences: a prefix key waits for the next, shows what could follow in the command line after 400ms, and a key that is both a command and a prefix (`z` in a thread) acts alone after a short wait. Add a new sequence's label to the table in `use-keys.ts`; do not add a second listener.
- Every screen renders inside `Screen` (`components/screen.tsx`), which draws the statusline and the command line, binds the keys every screen shares (`:`, `/`, `?`, `Space`, `C-k`, `z`), and merges the screen's own `keys` and `:` `commands`. Every key a screen offers has a `:` command, and the keys screen (`routes/keys.tsx`) lists them.
- Nothing floats but the palette and the `:` completions. Toasts, undo offers, pending-key hints, questions (`discard draft? y/n`) and errors all live in the command line through `lib/undo.ts`; an undoable action is pushed there with the line that announces it.

## Design

- The whole interface is one character grid, the way a terminal editor is: Commit Mono at 14px on 22px rows, so one cell is 8.4 × 22 px. Every horizontal measure is in `ch` and every vertical one a multiple of 22px (`h-row`, `leading-row`). Build screens from `Row`, `Cell`, `Fill` and `Blank` in `components/row.tsx`, and take column widths from `lib/columns.ts`, so the inbox, palette and thread line up. Nothing sits at a fractional row.
- Hierarchy is brightness and weight only. Tokens live in `src/renderer/styles/globals.css` and the default palette is switched off: `bg`, `raise` (statusline, panels), `sel` (cursor row), `faint`, `dim` (metadata), `fg` (text), `bright` (unread, headings, keys), `accent`, `on-accent`. Unread is weight, errors are reverse video (`error` in `bg-bright text-bg`), labels and times are dim.
- The one accent appears in exactly three places: the cursor (the `▌` glyph on the list row, message, provider or reply header, and the insert caret), the selected row's bar, and the statusline's mode cell in insert mode. Nothing else is ever coloured.
- There are no boxes except the palette and the `:` completions (`Panel`, an inset `faint` outline on `raise`). No borders, shadows, radii or transitions, except the toast ticks fading and the list fading behind the palette.
- Text fields are `Field` (`components/field.tsx`): the browser's input laid transparently over a mirror of its text, so the caret can be drawn as a full accent cell (hollow when the field is current but unfocused). Fields have no boxes; the caret is what shows where you are.
- Row 35 is the statusline (`raise` band: mode cell, where, info, sync, position) and row 36 the command line (`:` and `/` input, pending-key hints, toasts with `z undo`, insert-mode hints). The dark scheme is the default; `:theme light` switches the same scale over through the `light` class.
- The font is bundled from `@fontsource/commit-mono` (400, 400 italic, 500, 600) and loaded in the renderer entry, since the renderer loads nothing remote; message frames load the same files through `?url`. Every glyph the design uses (`▌ ● ★ › ‹ ▮ ▯ ✓ — · ⌘`) is in the face, so the grid never falls back.

## Imports

- Use the `#desktop/*` alias for anything outside the importing file's directory, with `.ts`/`.tsx` extensions.
- The renderer depends on no shared UI package: every primitive is terminal-native and lives in `src/renderer/components`.

## Routes

- File-based routes live in `src/renderer/routes/`. The router plugin rewrites `src/renderer/routeTree.gen.ts` on `dev` and `build`; commit it.
- Routes follow Web's shape: `Route = createFileRoute(...)({ ... })` first, then the page component; the loader awaits every query the page renders from and returns nothing.
- The router uses hash history, because the built app loads its renderer from a file.

## Environment And Telemetry

- The app has no `.env.schema`: it reads no configuration from the environment. The one variable main reads, `ELECTRON_RENDERER_URL`, is electron-vite's dev server handshake. Per-user settings, such as accounts, belong in the app's own local store.
- The app sends no telemetry yet, so it does not follow `docs/TELEMETRY.md`. Adding any reporting is a deliberate decision that needs the user's consent in the app.
