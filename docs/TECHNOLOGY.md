# Technology

## Runtime

| Area           | Choice                                                                              |
| -------------- | ----------------------------------------------------------------------------------- |
| Tooling        | Bun workspaces with isolated linking; a Cargo workspace; Task; Turborepo for checks |
| Infrastructure | Alchemy on AWS, Cloudflare DNS                                                      |
| Desktop        | Electron, React and TanStack Router; IMAP and SMTP synced into SQLite               |
| Web            | React, TanStack Start and Router                                                    |
| Mobile         | Expo and Expo Router, Uniwind and HeroUI Native, built by EAS                       |
| Contract       | OpenAPI, generated from Argo's routes by aide; hey-api for the TypeScript client    |
| API            | Rust and axum on Lambda, as a container image                                       |
| Client data    | `@ftll/client` React SDK over TanStack Query                                        |
| Database       | PlanetScale Postgres, Atlas migrations, compile-time-checked `sqlx`                 |
| Authentication | WorkOS AuthKit                                                                      |
| Webhooks       | Hookdeck, one project per AWS account, relaying to every stage                      |
| Billing        | Polar, merchant of record with the GitHub repository benefit                        |
| Feature flags  | PostHog, from an OpenFeature flag manifest                                          |
| Telemetry      | OpenTelemetry over OTLP to Axiom, from the browser through Argo to the database     |
| Errors         | Sentry, one project per service, declared by a custom Alchemy provider              |
| Environment    | Varlock, AWS Parameter Store, Alchemy runtime bindings                              |

## Request and deployment flow

`infra/backend/index.ts` and `infra/frontend/index.ts` declare independent
API and website stacks. Each declares its own providers and state backend;
frontend reads the backend's persisted API URL. `task deploy` runs Argo then Web;
`STACK=backend|frontend` selects one. Frontend owns the public CloudFront Router
and sends `/api/*` to Argo. `task dev` starts backend, then frontend once
backend's API URL is saved, in Turborepo's terminal UI, behind a locally
emulated copy of the same Router. Web gets
its public origin from the Router, and Argo derives it from forwarded request
metadata. Custom-domain DNS/TLS remains deferred.

Argo owns product endpoints, authentication callbacks, and webhooks.
Browser requests use session cookies; web SSR forwards the WorkOS access token,
and the [native app](../apps/native/README.md) sends its own WorkOS
application's access token, which Argo verifies against that application's
signing keys. The native app signs in with WorkOS directly, so Argo stores a
user new to the stage at their first request.
Authenticated product operations use an application-owned UUID mapped from the
verified WorkOS subject, not the provider ID. The web app uses the
[React SDK](../packages/client/README.md) for one-shot requests, not a sync engine.

Argo's deployment gives each stage a PlanetScale branch and roles on the hand-made
`ftll` database, then brings the branch to `db/schema.sql` with Atlas.
See [deployments](./DEPLOYMENTS.md) for stage selection, credentials, state,
and resource lifecycle.

`db/schema.sql` owns the schema. Atlas owns migrations; Argo's repositories
query it with `sqlx` over one lazily connected pool, and every query is checked
against the migrated schema at compile time from the committed `.sqlx/` cache
that `task db:prepare` writes. Docker supports Alchemy's local AWS emulator, Atlas's
temporary databases, `task db:prepare`'s temporary Postgres, and Argo's Lambda
image build; `task dev` runs Argo itself under `cargo lambda watch`. See [billing](./BILLING.md) for purchases and repository
access.

## Webhooks

Vendors never deliver to a stage. Each AWS account has a Hookdeck project,
and the backend stack declares its pieces through custom providers,
`infra/providers/hookdeck.ts` and `infra/providers/workos.ts`:

- a `workos` source, registered as the WorkOS environment's webhook endpoint,
  which verifies WorkOS's signature on every delivery;
- an alert that emails the project's members when a delivery fails its last
  retry;
- one connection per cloud stage to its Argo Function URL, retrying with
  exponential backoff for about a day;
- in the development project, one `laptops` CLI connection. `task dev` runs a
  pinned `hookdeck listen` on it, so every running laptop gets its own copy of
  each delivery at its local Argo. Deliveries sent while a laptop is off are
  dropped, not queued.

Every stage acts on every delivery. Argo verifies Hookdeck's
`x-hookdeck-signature` with the project's signing secret instead of the
vendor's; it carries no timestamp, so retries and replays verify hours later.
Whichever stage deploys first creates the shared pieces, and removing a stage
deletes only its own connection. Hookdeck has a Polar source type too, for when
Argo needs Polar's events.

## The contract and code generation

Argo's routes are the contract. Each module registers its endpoints with
[aide](https://docs.rs/aide), which documents them from their Rust types:
request and response bodies from their `JsonSchema`, each endpoint's failures
from its error type, and authentication from the `Caller` extractor. Because
the document is derived from the code that serves the requests, it cannot
describe an endpoint the server does not implement.

`task generate` runs it through Turborepo in two steps:

- `argo#generate` runs `services/argo/src/bin/openapi.rs`, which writes
  `services/argo/openapi.json`.
- `@ftll/client#generate` runs [hey-api](https://heyapi.dev)
  (`@hey-api/openapi-ts`) on that document and writes `src/generated/`: the
  types, one SDK function per operation, and a bundled fetch client, minus
  browser redirects and webhooks. The client's configuration in
  `packages/client/src/client.ts` and the query and mutation factories in
  `packages/client/src/api.ts` stay hand-written.

Generated output is committed and CI fails when it is stale, so every API
change shows up as a diff of `openapi.json`. Breaking-change detection on that
diff is planned for CI.

## Dependency compatibility

[`package.json`](../package.json) owns versions and catalogs;
[AGENTS.md](../AGENTS.md#dependencies-and-catalogs) owns dependency policy.
Declare each imported package, CLI, and configuration plugin in its consuming
workspace. After changing manifests, run `task install` and `task ci`.

Rust versions live in the root `Cargo.toml` `[workspace.dependencies]`, and the
compiler in `rust-toolchain.toml`. After changing them, run `task ci`.

Keep these pins aligned when upgrading:

- `turbo` is pinned exactly because the Cargo workspace support it runs Rust
  checks through is experimental. Read the docs bundled in the installed
  package before changing `turbo.json`, and rerun `task ci` after an upgrade.
- aide is pinned exactly (`=0.16.0-alpha.4`, the line built on schemars 1)
  and hey-api (`@hey-api/openapi-ts`) too; both are pre-1.0. After upgrading
  either, run `task generate` and review the `openapi.json` and client diffs.
- Host tools are pinned in `mise.toml`, except Bun, pinned by `package.json`'s
  `packageManager`, and Rust, by `rust-toolchain.toml`. After changing any of
  the three, run `task install:lock` and commit `mise.lock`;
  `task install FROZEN=true` refuses a tool it does not record. mise itself is pinned as `MISE_VERSION` in `Taskfile.yml`, with a
  checksum per platform, and as `min_version` in `mise.toml`; bump them
  together.
- `cargo-lambda` in `docker/lambda.Dockerfile` builds Argo's image; the Rust
  toolchain inside it comes from `rust-toolchain.toml`. `task dev` runs the
  release `mise.toml` pins; bump both together.
- `sqlx-cli` in `mise.toml` must match the `sqlx` version in `Cargo.toml`,
  because the query cache format follows the crate; bump both together, then
  rerun `task db:prepare`.
- After bumping oasdiff, run `task lint:api` against a known breaking change to
  confirm it still fails.
- Effect is `4.0.1` in the catalog, beside `@effect/platform-bun`, which
  infra declares because Alchemy's CLI runs under Bun and the isolated linker
  only resolves what infra declares; bump them together. The `@effect/*`
  companions Alchemy depends on resolve to the same release through their
  `^4.0.0` ranges, with no overrides, and `task ci` fails if `bun.lock` ever
  holds two Effect 4 versions. Alchemy and `@alchemy.run/frontend-frameworks` use `2.0.0-beta.81`,
  which is built against Effect `4.0.0` and peers on `^4.0.0`. Their peer
  ranges are not a guarantee: beta.77 claimed rc.112+ but crashed at runtime
  on rc.117's PascalCase `Config` constructors, which typecheck cannot catch. After changing either version,
  run an Alchemy command (for example `task aws:bootstrap`) and the production
  web build, not only the checks.
- `patches/alchemy@2.0.0-beta.81.patch` fixes two bugs that beta.81 still
  has, each in both `src/` and `lib/`. Drop each part when an upgrade ships
  its fix. Bun cannot apply a patch that adds a file
  ([oven-sh/bun#33571](https://github.com/oven-sh/bun/issues/33571)), so a
  patch may only change files the package already ships.
  - The cloud Router stores URL-route metadata under the router's
    KeyValueStore namespace but its edge function looked it up without one,
    so `/api/*` fell through to Alchemy's placeholder origin. After upgrading,
    check `/api/v1/products` through a deployed Router.
  - The dev `Website/Server` copied each `env` value into `process.env` with
    `String(value)`, so Redacted values (Web's WorkOS secrets, the OTEL
    headers) reached Vite as the literal `<redacted>` and every page
    answered 500. The patch unwraps them with `Redacted.value`. After
    upgrading, check that `/` renders through the local Router under
    `task dev`.
- `varlock-effect-plugin@0.5.0` peers on `^4.0.0-rc.117`, which 4.0.x
  satisfies, and emits the PascalCase `Config` constructors introduced in
  rc.114.
- The lockfile's nested Effect 3 satisfies `@hookform/resolvers`' optional peer.
  Do not override that peer with Effect 4 or mix values from the two versions.

## Feature flags

`flags/manifest.json` owns keys, types, descriptions, and fallback values.
PostHog owns live values and targeting. Every stage shares one PostHog project,
so only `task deploy STAGE=prod` publishes: its `EnsureFlags` Action creates each
missing manifest flag disabled, with an everyone condition, and never edits an
existing flag. A deleted, archived, or case-conflicting key fails the deploy.
The manifest's `defaultValue` is only the fallback and never changes a live
setting.
Deleting a stage does not delete flags. See [provider configuration](./DEPLOYMENTS.md#provider-configuration).

The manifest follows the OpenFeature CLI's flag manifest schema, but no CLI
runs: the deploy's `EnsureFlags` Action and Argo read it directly.
`services/argo/build.rs` reads it at compile time and generates one `Flags` method per flag, such as
`customer_dashboard`, so a flag missing from the manifest is a compile error.
The web app evaluates no flags itself; it reads the account's `features`.

`GET /api/v1/account` evaluates `customer-dashboard` using the provisioned UUID
as the request's `targetingKey`. Customer identity never goes into global provider
context. Signed-out requests return `dashboard: false` without evaluating flags.
The SDK carries the account result through SSR and browser navigation.

Argo evaluates flags against PostHog's remote evaluation API with a two-second
timeout, no retries, and no evaluation analytics. Failed evaluations use the
manifest fallback. Keep release flags' fallbacks `false`, because PostHog omits
inactive flags. Changes take effect on the next server evaluation without a
deploy. Runtime evaluation uses the project token. See [environment](./ENVIRONMENT.md) for
secret ownership.

`customer-dashboard` gates `/dashboard` and `/settings/billing`.
Sign-in returns to `/dashboard`; enabled users see it, and disabled users
go home. Keep it disabled in a stage until the billing setup and release
checks in their runbooks pass.
