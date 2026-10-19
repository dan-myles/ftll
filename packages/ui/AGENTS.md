# UI Package

`packages/ui` is a web-only shared UI package.

## Scope

- This package is consumed by `apps/web` and `apps/desktop`'s renderer.

## React Boundary

- `react` and `react-dom` are package peers, not bundled runtime dependencies.
- Keep local development and typecheck dependencies aligned to the repo-wide `react` catalog.
- Do not pin this package to a separate React version from the consuming web app.
- Do not add `"use client"` directives for TanStack Start usage. This repo does not need Next.js client/server component markers.

## Component Policy

- Preserve the existing shadcn/radix component patterns unless there is a concrete reason to change them.
- Avoid opportunistic upgrades to shadcn-adjacent component libraries.
- Prefer narrow, local edits over broad rewrites of generated or copied component primitives.

## Imports

- Use the `#ui/*` alias for internal package imports.
- Do not import from `apps/*`.
- Do not self-import UI internals through `@ftll/ui/*` from inside the UI package.
- Keep package exports stable under the existing `./components/*`, `./hooks/*`, and `./lib/*` subpaths.
