# web/

FTLL's websites, in TypeScript on Bun. This file extends the root `AGENTS.md`; nothing here
touches the Rust product in `native/`, and nothing in `native/` depends on this folder.

## Commands

Run from the repository root (Task) or from `web/` (Bun):

```sh
task dev:site        # the landing page on http://localhost:3400 (bun turbo run dev --filter=@ftll/site)
task check:web       # oxfmt, oxlint (type-aware), tsrs, the build, knip and jscpd
task fix:web         # format and apply lint fixes
task build:site && task start:site   # the production build, served by Bun
```

## Layout

- `apps/<name>/`: one app per folder, named `@ftll/<name>`. `apps/site` is the landing page
  (TanStack Start, server-rendered).
- `packages/<name>/`: shared TypeScript, once a second app needs it. Hoist only on real reuse.
- `tooling/`: the shared configs every workspace extends: `@ftll/tsconfig`, `@ftll/oxlint-config`
  (presets `base`, `react`, `tanstack`) and `@ftll/oxfmt-config`.

## Rules

- Dependencies: every version is pinned exactly in `package.json`'s `catalog` or a named
  `catalogs` entry (sorted), and workspaces name it as `catalog:` or `catalog:<name>`. Never a range.
  Bun links each workspace's own dependencies only (`bunfig.toml`, isolated linker), so a missing
  declaration fails instead of borrowing a hoisted copy.
- Tool versions: Bun's pin is `packageManager` in `package.json`; Task's is in the root `mise.toml`.
- TypeScript is strict (`tooling/typescript/base.json`) and type-checked by `tsrs`.
- Lint is oxlint with ultracite's rules, type-aware through `oxlint-tsgolint`. A suppression names
  its reason; an unused one is an error.
- No `useEffect`: derive during render, act in the event handler, or start and stop an external
  system from a ref callback that returns its cleanup (see the site's Möbius figure).
- Imports use the app's `#<app>/*` alias for anything outside the current folder, never `../`,
  and always carry the `.ts` or `.tsx` extension.
- An app's `src/` has `routes/` (TanStack Router files that only render a feature's screen),
  `features/<domain>/` (screens and what a domain owns), and flat `lib/` and `components/` for
  domain-free code. A component with private children is a folder whose `index.tsx` is the
  component; no barrels.
- Each app keeps a `DECISIONS.md`: one bullet per decision, naming the code it covers.
- No analytics, no third-party requests at runtime, no environment baked into a build.
