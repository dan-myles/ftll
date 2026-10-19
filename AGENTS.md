# Bun and Rust Monorepo Agents.MD

This is a Bun and Rust monorepo. Bun workspaces manage TypeScript packages, a Cargo
workspace manages Rust crates, Task is the entry point for every repository command,
Turborepo runs checks across both languages, and Alchemy manages AWS infrastructure
and local development processes. Every workspace may include its own `AGENTS.md`.

## Workspace Rules

- Keep root rules general to the monorepo.
- Put package-specific rules in that package's `AGENTS.md`.
- Never install dependencies in repo root; install in the target workspace. Turborepo is the only root dependency because it orchestrates every workspace.
- Avoid circular dependencies: `apps/*` may depend on `packages/*`, not the other way around.
- Rust lives in the Cargo workspace at the root: deployable services in `services/*`, one binary crate each, and shared libraries in `crates/*`. `apps/`, `packages/`, and `tooling/` stay TypeScript-only, and the two languages meet only at Argo's OpenAPI document, `services/argo/openapi.json`: aide generates it from Argo's routes, and hey-api generates the TypeScript client from it.
- Every deployed Rust service declares its environment in its own `.env.schema`, like an app. Its directory is also a Bun workspace whose `package.json` only declares the Varlock packages that schema loads and runs `env:generate` and `env:audit`; Rust dependencies still come from Cargo. Library crates have no `package.json`.
- Services depend on `crates/*` and never on each other. Code moves into a library crate only when a second service needs it; until then it stays a private module of its service. No catch-all crate: each has one subject. Library packages are named `ftll-<name>` in unprefixed directories; services are named bare.
- Never edit `tsconfig*.json` files unless explicitly requested.
- Every workspace with TypeScript ships a `tsconfig.json` extending a `@ftll/tsconfig` preset, and its `typecheck` script runs `tsc` against it. Creating that file for a new workspace is expected. Never pass compiler options, file lists, or `--types` on the command line: editors only read the tsconfig, so the two would check different programs.
- Repo-local skills live under `.agents/skills/` as the vendor-neutral source of truth.
- `.claude/skills` is a symlink to `.agents/skills`; never add a duplicate skill under `.claude/`.
- Keep repo-tracked skills concise and reusable.

## Architecture

Backend code uses explicit application modules. The
specification is [docs/MODULES.md](./docs/MODULES.md); the rules for working inside
Argo are in [services/argo/AGENTS.md](./services/argo/AGENTS.md). Keep the specifics
there, not here.

The invariants that apply across the monorepo:

- Organize by subject, not by transport. Where a route grouping and a subject
  disagree, the subject wins and the endpoint moves.
- Imports follow each workspace's declared boundaries. Share code through public
  APIs and keep implementations private. If a boundary check fails, move the code
  rather than adding an exception.
- Packages take values as parameters and declare no environment of their own.
  Apps declare what they need `@required` in their own `.env.schema` and read it
  through what that schema generates (Web's typed `process.env`, infra's Effect
  `Config`, the `Env` struct in Rust), never as a function argument and never by
  an undeclared key.
- Wire errors are declared once, in the service that returns them: in Argo, one
  variant of the module's failure enum, fixing its status, `snake_case` code,
  and customer-facing message. Services
  return the failure type directly; nothing translates them. A failure a caller always catches stays
  private to its module. A failure nobody should handle is a defect:
  `Effect.orDie` in TypeScript, an `anyhow` error through `?` in Rust.
- Each table has one module that reads and writes it. Cross-module reads use
  public operations returning plain results, never repositories or query builders.
- Every service, the browser included, follows [telemetry](./docs/TELEMETRY.md):
  OpenTelemetry through the standard `OTEL_*` variables its stack binds,
  `traceparent` continued and sent only to the application's own origins, and
  errors to Sentry linked to their traces.

## Dependencies And Catalogs

- This repo uses Bun's isolated linker, pinned in `bunfig.toml`, so every `bun install` links each workspace's own dependencies. Never hoist dependencies between workspaces or override the linker.
- Every workspace must declare each package it imports, invokes, or loads in its own `package.json`. This includes plugins loaded from configuration files.
- A root catalog entry only centralizes a version. It does not declare or install that dependency for a workspace.
- When adding or moving package usage, verify the dependency is declared in every consuming workspace. Never rely on another workspace's dependencies or an existing `node_modules` layout.
- Bun workspaces use catalogs to centralize dependency versions.
- Before adding a dependency, check the root `package.json` `workspaces.catalog` and `workspaces.catalogs.*` entries first.
- If a dependency already exists in the general catalog, use `"catalog:"` in the workspace `package.json`.
- If a dependency exists in a grouped catalog, use `"catalog:<group>"`.
- If a new dependency is likely to be shared, add it to the appropriate root catalog first.
- If a dependency is truly one-off and unlikely to be shared, a direct version is acceptable.
- Do not run `bun add` blindly; prefer editing `package.json` to preserve catalog usage.
- Rust dependency versions live in the root `Cargo.toml` under `[workspace.dependencies]`, the Cargo counterpart of the catalog. Each crate declares every dependency it uses with `{ workspace = true }`. A service's `package.json` declares only its Varlock packages.
- `task ci` checks the Rust dependency graph: `cargo-deny` (`deny.toml`) rejects crates with RustSec advisories, non-permissive licenses, sources other than crates.io, a dependency two crates declare separately, and workspace dependencies nobody uses; `cargo-shear` rejects dependencies a crate declares but never uses. Ignore an advisory only in `deny.toml`, with a reason.

## Code Standards

- Prefer named `Effect.fn("subject.operation")` for reusable Effect operations, including zero-argument operations; invoke them as functions. Keep `Effect.gen` for stack and layer construction and local sequencing. Keep span names stable and put per-call details in attributes.
- Use TSDoc-style declaration documentation with concise plain-language summaries and `@remarks` for additional explanation.
- Use TypeScript with strict mode enabled.
- In Rust, name spans after the operation with `#[tracing::instrument(name = "subject.operation", skip_all)]`, document items with `///` and modules with `//!`, return errors instead of panicking, read the current time with `chrono::Utc::now()`, and keep `cargo clippy -- -D warnings` clean. Lint levels live in the root `Cargo.toml` under `[workspace.lints]`; `clippy.toml` holds their settings and bans the APIs that break a repository rule, naming the replacement. Fix the code a lint flags; silence one only with `#[expect(lint, reason = "...")]` on the narrowest item, never `#[allow]`.
- In Effect code, use `DateTime` for timestamps, arithmetic, comparisons, and formatting. Read the current time with `yield* DateTime.now` so it uses Effect's clock; avoid `new Date()`, `Date.now()`, and `Date.parse()` in Effect workflows.
- Do not use `any`.
- Import shared modules using workspace names, for example `@ftll/ui`.
- Do not use relative imports across packages.
- Prefer named imports.
- Do not use default function exports.
- Use path aliases configured by each workspace. Declare a workspace's alias in its `package.json` `imports` (`"#web/*": "./src/*"`), which Bun, Node, Vite and Alchemy all resolve at runtime; a `tsconfig.json` `paths` entry alone only satisfies `tsc`.
- Prefer single word variable/function names.
- Avoid `try {} catch() {}` where possible, prefer to let exceptions bubble up.
- Do not use `useEffect` in React code. Derive values during render, do work in the event handler that caused it, run on-arrival work in the route `loader`, let a query's `refetchInterval` decide when polling ends, subscribe to external stores with `useSyncExternalStore`, and reset state with `key`. Vendored `@ftll/ui` primitives are exempt. Anything else needs a comment naming the external system it synchronizes with.
- Avoid `else` statements where possible.
- Do not make useless helper functions, inline functionality unless the function is reusable or composable.
- Do not create local object-shape shim helpers just to remap fields from one object to the same or nearly same object. Inline the object at the call site, or define a real schema/type/adapter only when there is a reusable boundary.
- Prefer early returns over nested `if` statements.
- Use blank lines inside handlers to separate setup, reads, decisions, writes, and returns. Keep related statements together instead of adding space between every line.
- Host tools are pinned in `mise.toml`, Bun in `package.json`'s `packageManager` and Rust in `rust-toolchain.toml`, with every download's checksum in `mise.lock`. Task downloads mise and runs `mise install`, and every task puts mise's shims first on PATH. Add a tool there, then run `task install:lock`; never add a Taskfile download or a global `cargo install`. mise only installs tools: declare no mise tasks or env, since Task is the entry point and Varlock owns environment variables.
- Use block comments for module overviews and major sections, especially infrastructure composition roots. Explain non-obvious ownership, ordering, failure behavior, and version-specific workarounds; keep small function bodies uncluttered and avoid narrating individual statements.

## Workflow

- Run targeted workspace checks while iterating, for example `task ci -- --filter=argo` or `task ci -- --filter=@ftll/web...`.
- Task is the root entry point. It runs Turborepo as `bun turbo` to parallelize and cache `generate`, `format`, `lint`, `typecheck`, `test`, and the uncached fix, env, and clean scripts, for TypeScript and Rust alike. Task never calls `cargo fmt`, `clippy`, `check`, or `test` itself.
- Turborepo reads the Cargo workspace natively through the experimental `experimentalCargoWorkspaces` flag, so `turbo` is pinned to an exact version. Its behavior can change between versions: read the docs bundled in the installed `turbo` package (`node_modules/turbo/docs`) before changing `turbo.json`.
- Turborepo never runs builds or deploys; Alchemy owns those through Task. Its only persistent tasks are infra's `dev:backend`, `dev:frontend`, and `dev:webhooks`, which `task dev` starts in the terminal UI with `--ui=tui` (`UI=stream` for plain logs). Keep `ui` in `turbo.json` as `stream` and add no other persistent tasks.
- A TypeScript workspace joins the checks by defining the standard script names; its `clean` script must remove `.turbo`. A Rust crate joins automatically; add check-only cargo overrides for filtered runs to the root `turbo.json` as `<crate>#format`, `#lint`, `#typecheck`, `#test`, `#format:fix`, and `#lint:fix`, like `argo#lint`. Never put a `turbo.json` in a crate directory: a service's Bun package would read it too and run every cargo task twice.
- `task generate` writes Argo's OpenAPI document from its routes, then regenerates the TypeScript client from it with hey-api. Commit both with the API change; CI fails when either is stale.
- `task db:prepare` checks Argo's SQL in a disposable Postgres built from the committed migrations plus `db/schema.sql`, the way a new stage's branch is built, and rewrites its compile-time query cache, `services/argo/.sqlx`. Run it after changing a query or the schema and commit the cache; CI fails when it is stale.
- `task ci` and `task lint` end with `task lint:api`, which compares Argo's `openapi.json` with `origin/main`'s using the [oasdiff](https://github.com/oasdiff/oasdiff) `mise.toml` pins, and fails on a change that breaks existing clients, such as a removed endpoint or a new required field. Break the API only on purpose: then run `task ci ALLOW_BREAKING=true`, which reports the change without failing.
- Tests, when explicitly requested, should cover business logic. Do not add transport, adapter, or framework-wiring tests.
- Before finishing substantial work, prefer `task ci`.
- Before committing, prefer `task ci:fix` and then `task ci` when practical.
- Follow existing local patterns before introducing new ones.
- Do not start long-running dev servers unless explicitly asked.
- Use conventional commits, with scopes when they add clarity.
- Never add `Co-authored-by` trailers for AI tools, assistants, bots, or model vendors unless explicitly requested.
- Keep PR and status summaries short and high signal.

## Tech Debt

- Always remove tech debt when it is safe to remove. When relocating, sharing, or replacing code, delete the now-redundant original in the same change — do not leave duplicated definitions, dead imports, or superseded files behind. If removal is unsafe (unclear ownership, external consumers, behavior parity in doubt), surface it instead of silently leaving it.

## Documentation

- Treat `docs/ENVIRONMENT.md` as the authoritative runbook for adding, changing, syncing, or removing runtime environment variables.
- When updating code, check whether related documentation exists (root `README`, package `README`s, `AGENTS.md` files, `docs/`, inline doc comments referencing routes/paths/APIs) and propose updates in the same change. Don't silently leave docs describing the old behavior — either update them or explicitly call out which doc you decided to leave and why.
- When adding, removing, or renaming environment variables — including in AWS Parameter Store or `.env.schema` files — regenerate checked-in env output and update every doc that references the key in the same change. Never edit generated `env.generated.*` files by hand. Always grep for the variable name across `*.md`, `AGENTS.md`, `README.md`, and `docs/` before finishing. Stale env documentation is the most common cause of broken onboarding.
