# FTLL

FTLL's desktop email client, web application, mobile app, and API, built with
Bun, TypeScript, Rust, Electron, Expo, and Alchemy on AWS.

## Repository

```text
apps/desktop      Electron email client for macOS, Linux and Windows
apps/web          TanStack Start web application
apps/native       Expo app for iOS and Android
services/argo     Rust HTTP API (axum on Lambda)
crates            shared Rust libraries, added when a second service needs them
packages          client SDK, UI, and shared TypeScript
docker            Lambda container image build for Rust services
infra             Alchemy stack
tooling           shared lint, format, and TypeScript configuration
scripts           environment, provider, and generation tools
db                SQL schema and Atlas migrations
assets            placeholder brand assets
```

## Architecture

A modular monolith. Argo is one Lambda split into modules that own their data and
talk to each other through named operations; the web app is a separate
deployable.

**Argo's routes are the contract.** Each endpoint is typed Rust: its request,
its response, and exactly the failures it can return. aide documents them into
`services/argo/openapi.json`, and hey-api generates the TypeScript SDK
`packages/client` wraps from that document, so a change breaks the frontend at
build time rather than in production. `task generate` regenerates both, and the
document's diff shows every API change.

**Code is organized by subject, not by URL.** Route groups usually line up with
subjects, but where they disagree the subject wins and the endpoint moves. Files
are named for their role. Argo modules expose public services, keep
implementations private, and follow the documented dependency graph. Module
dependencies must remain acyclic.

See [Argo](./services/argo/README.md) for how the API is put together, and
[Application modules](./docs/MODULES.md) for the full specification.

## Development

Install Git, [Task](https://taskfile.dev/installation/) and Docker; `task install`
installs every other tool at its pinned version through [mise](https://mise.jdx.dev).
Follow [setup](./docs/SETUP.md) for access, credentials, your first run, and
shipping. Then use:

```sh
task install
task aws:login
task doctor
task dev
```

`task dev` starts both stacks on your personal stage, `$ALCHEMY_STAGE` or your
username, each in its own pane of Turborepo's terminal UI. Web starts once
Argo's API URL is saved. `STACK=backend` or `STACK=frontend` starts one.

Docker runs Alchemy's local AWS services, Atlas's temporary Postgres databases, and
the build of Argo's Lambda container image for deploys. Under `task dev`, Argo
runs on your machine with `cargo lambda watch`, which rebuilds it on every change.
Local development also uses real cloud databases and provider APIs. Stop with Ctrl+C.

Both Alchemy stacks live in `infra`. `task deploy` deploys Argo then Web;
`STACK=backend` or `STACK=frontend` selects one. Polar products are configured
in Polar's dashboard, not deployed from here.

Run `task ci` to regenerate the API document and client and run environment, formatting,
lint, TypeScript, Rust, and Rust dependency checks, then check that the API document
breaks no client of `origin/main`'s; `task ci:fix` applies formatting and
lint fixes. `task format`, `lint`, `typecheck`, `test`, and `generate` run one
step, with `format:fix` and `lint:fix` beside them; `lint` includes the API
check, `task lint:api`. Run `task --list`
for all commands. Turborepo runs the workspace checks in parallel, Cargo crates
included, and replays unchanged results from `.turbo/cache`. Pass its flags after
`--`: `task ci -- --filter=argo` checks Argo, and `task ci -- --force` ignores the
cache. Turborepo runs no deploys, and runs `dev` only to start both Alchemy
stacks under `task dev`.

Lint and formatting presets come from [Ultracite](https://www.ultracite.ai/docs),
through `tooling/oxlint/presets` and `tooling/oxfmt/presets`. React workspaces use the shared
React preset; the web app and React SDK also use its TanStack preset. The base
preset allows TSDoc's `@remarks`; Effect-specific conventions stay in the Effect
preset.
Rust uses `rustfmt` and `clippy` with warnings denied: clippy's pedantic group
plus restriction lints against panics and stray output, set in the root
`Cargo.toml` under `[workspace.lints]` and configured by `clippy.toml`. Argo's public APIs,
allowed dependencies, and table ownership are documented in its architecture
guide and reviewed with code changes.
The formatter preserves our semicolon-free style, import groups, and authored
package manifest order. Optional JavaScript plugins, including `anti-slop`,
are not enabled.

## Rename the template

Replace the template's name with your own from the repository root:

```sh
bun scripts/src/replace.ts
```

It asks for the current and new identifiers (`ftll`) and display names (`FTLL`),
rewrites tracked files and paths, then reinstalls, regenerates, and formats.
Review the diff before committing.

## Documentation

- [Setup](./docs/SETUP.md): access, tools, your first run, day to day, and shipping
- [Technology](./docs/TECHNOLOGY.md): architecture, dependency compatibility, and flags
- [Application modules](./docs/MODULES.md): how backend code is laid out, and why
- [Environment](./docs/ENVIRONMENT.md): configuration, secrets, and variable changes
- [Deployments](./docs/DEPLOYMENTS.md): stages, state, migrations, CI, recovery, and account setup
- [Billing](./docs/BILLING.md): Polar checkout, repository access, and refunds

Package usage lives beside the code: [Argo](./services/argo/README.md),
[React SDK](./packages/client/README.md), [web](./apps/web/README.md), and
[native](./apps/native/README.md).
See [AGENTS.md](./AGENTS.md) for repository and dependency rules.
