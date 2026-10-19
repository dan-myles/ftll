# Desktop App

`apps/desktop` is the Electron email client.
Stack: Electron + electron-vite + React + TanStack Router + TanStack Query + Tailwind CSS, packaged by electron-builder.

This file extends the root `AGENTS.md`.

## Available Commands

- `bun run typecheck`, `format`, `format:fix`, `lint`, `lint:fix`, `clean`
- Run and package the app through Task: `task desktop` and `task desktop:package`. `bun run build` only bundles into `out/`.

## Processes

- `src/main/` runs in Node.js with Electron's APIs. Anything that touches the disk, the network, credentials, or the OS belongs here.
- `src/preload/` only exposes the bridge. Never add a channel-specific function or expose `ipcRenderer` there.
- `src/renderer/` is a browser page with no Node.js. Never import `electron`, `node:*`, or `#desktop/main/*` from it.
- `src/shared/` holds what more than one process imports: today, only the IPC contract. It imports neither Electron nor Node.js.
- Main's entry is an ES module, and Electron fires `ready` only after it has finished evaluating: start up from `app.on("ready")`, never a top-level `await app.whenReady()`.

## IPC

- Every request is one entry in `contract` in `src/shared/ipc.ts`, named `subject.operation`, with zod schemas for its input and output. Implement it in the `serve({...})` call in `src/main/index.ts`; the types fail until you do.
- Read channels in the renderer with `query(channel, input)` from `#desktop/renderer/lib/bridge.ts`: prefetch it in the route's `loader` and read it with `useSuspenseQuery`. Call `bridge.invoke` directly only from `useMutation`.
- Main treats every input as untrusted, because the renderer displays mail from strangers.

## Security

- Keep every window `sandbox: true`, `contextIsolation: true`, `nodeIntegration: false`.
- The window never navigates: links open in the default browser. Keep `will-navigate` and the window-open handler denying.
- The built renderer's Content Security Policy comes from the `csp` plugin in `electron.vite.config.ts`. Loosen it only for a named need.
- Render message HTML only inside a sandboxed iframe, never in the app's own document.

## Dependencies

- Main and preload bundle every dependency, so every package is a devDependency and the packaged app ships no `node_modules`. A native module would need an exception; prefer what Electron's Node.js has built in.

## Imports

- Use the `#desktop/*` alias for anything outside the importing file's directory, with `.ts`/`.tsx` extensions.
- Import shared UI from `@ftll/ui/components/*`, and icons from `@ftll/ui/components/icons`.

## Routes

- File-based routes live in `src/renderer/routes/`. The router plugin rewrites `src/renderer/routeTree.gen.ts` on `dev` and `build`; commit it.
- Routes follow Web's shape: `Route = createFileRoute(...)({ ... })` first, then the page component; the loader awaits every query the page renders from and returns nothing.
- The router uses hash history, because the built app loads its renderer from a file.

## Environment And Telemetry

- The app has no `.env.schema`: it reads no configuration from the environment. The one variable main reads, `ELECTRON_RENDERER_URL`, is electron-vite's dev server handshake. Per-user settings, such as accounts, belong in the app's own local store.
- The app sends no telemetry yet, so it does not follow `docs/TELEMETRY.md`. Adding any reporting is a deliberate decision that needs the user's consent in the app.
