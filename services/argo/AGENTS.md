# Argo workspace

Argo is a Rust crate: the FTLL HTTP API. `argo::app(&env)` returns an
axum `Router`; `main.rs` reads the environment, installs telemetry, and serves
it with `lambda_http`, flushing traces and logs after every invocation. Any host
supplying that environment can serve it. Read
`src/lib.rs` for composition and the route table.

Argo's routes are the API contract. aide documents each endpoint from its Rust
types, and `src/bin/openapi.rs` writes the result to `openapi.json`, which
`@ftll/client` generates its SDK from. Commit `openapi.json` with the
change that produced it: its diff is the API change. `task ci` fails when that
change breaks clients of `origin/main`'s document; see the root
[AGENTS.md](../../AGENTS.md#workflow).

## Architecture

Follow [application modules](../../docs/MODULES.md).

| Module  | Responsibility                                                     | Owned tables | Allowed module dependencies |
| ------- | ------------------------------------------------------------------ | ------------ | --------------------------- |
| Users   | Identity and deletion state                                        | `users`      | None                        |
| Auth    | Sign-in, callback, sign-out, current customer                      | None         | Users, Billing              |
| Account | Signed-in customer and dashboard flag                              | None         | Users                       |
| Billing | Polar customers, products, checkout, portal, purchases, and access | None         | Users                       |
| Signals | Client traces, logs, and errors, relayed to their backends         | None         | None                        |

- Module dependencies must remain acyclic and follow the table above. `ast-grep/rules/` holds ast-grep rules that enforce the table and the `services/` and `shared/` boundaries below; `task ci` runs them before clippy. Changing the table means changing `ast-grep/rules/modules.yml` in the same change, and a new module gets its own rule there.
- `src/modules/<subject>/mod.rs` declares the module's public service struct, its public types, and its public methods. Everything else in the module is a private child module; Rust's privacy is the boundary.
- `routes.rs` registers the module's endpoints with aide and returns them as `Routes`: `open` for anyone, `customer` for a signed-in customer. Each endpoint is a thin axum handler that extracts its inputs, calls the module's public service, and wraps the result; `op.id("billingGet")` names the operation. `Routes::tag` groups them under the module's name.
- `models.rs` holds the module's wire types, deriving `Serialize` or `Deserialize` with `JsonSchema`. `errors.rs` holds its failure enum (see [failures](#failures)).
- `handlers/<endpoint>.rs` implements one endpoint per file, as a function taking the service and plain inputs: the caller's `User`, the public origin, the decoded body. Only Auth's redirects take the request `Parts`, because AuthKit reads cookies from them. When a module owns several resources, name the file for the resource so `create` does not collide: `handlers/checkout_session.rs`, `handlers/portal_session.rs`.
- `repository.rs` owns SQL and row mapping for the module's tables. Repositories are private and never call external APIs. Every query uses `sqlx::query!`, `query_as!`, or `query_scalar!`, so it is checked at compile time against the schema the migrations build plus `db/schema.sql`. Every query names its columns: sqlx decodes a row by position, and production's column order is whatever its migrations left, so `ast-grep` rejects `SELECT *` and `RETURNING *`. Clippy rejects the unchecked `sqlx::query` functions; SQL that must be assembled at runtime uses `QueryBuilder`, or takes an `#[expect(clippy::disallowed_methods, reason = "...")]` saying why.
- Other private workflows and helpers are sibling files of `mod.rs`, such as Billing's `state.rs`.
- Across modules, use only a module's public service and types from its `mod.rs`, following the dependency table. Only `src/lib.rs` constructs module services.
- `src/error.rs` defines what an endpoint answers when it does not succeed: the `Failure` trait, `Error<F>` (one of a module's failures, or a defect), `Defect` for endpoints with no failures, and `AuthFailure` (`Unauthenticated`, `RequestOriginInvalid`), which authentication and the `Origin` extractor return.
- `src/shared/` holds request and protocol helpers used across modules: the public origin and its `Origin` extractor, cookies, and the `List` envelope. It must not import modules or infrastructure clients.
- `src/services/` holds shared infrastructure clients: the database pool, WorkOS, Polar, flags, the traced outbound HTTP client, telemetry. It is a dependency sink and must not import modules.
- `src/middleware/` implements the API's security schemes as axum middleware, one file per scheme, and consumes public module services. `src/lib.rs` wraps the authentication middleware around `Routes::customer` only. It refuses a request with `Unauthenticated` or `RequestOriginInvalid` before any handler runs, or stores the `Caller` (the `User` and the public origin) for the handler to extract. Handlers never authenticate. A handler that takes `Caller` is documented as requiring the session cookie or a bearer token, and as answering both failures.
- `src/lib.rs` composes the request stack from standard tower-http layers: sensitive headers, request id, `TraceLayer`, panic recovery, and timeout. Add cross-cutting behavior there as a tower layer, or as middleware that edits the response `next.run` returns, never as state stashed on the request for a later layer.
- `modules/signals` relays the browser's OTLP and Sentry envelopes, and the native app's OTLP, on `/api/v1/signals/*`; a request with no page origin is the native app's. Those routes speak other protocols, so they are the one set of routes outside `openapi.json`, registered with a reasoned `#[expect]`. Never add an API endpoint there.
- `src/webhooks/` verifies Hookdeck's signature on the raw deliveries it relays before calling public services. WorkOS deliveries use Users for identity persistence, then Billing to create or update the user's Polar customer.
- `src/openapi.rs` builds the document from `routes()` and fails on anything aide could not document; `src/bin/openapi.rs` writes it. `src/env.rs` is written by Varlock: never edit it by hand; run `task env:generate`.
- `build.rs` generates one `Flags` method per flag in `flags/manifest.json`, such as `customer_dashboard`, and `services::flags` includes them. Add a flag to the manifest, never a key string in code.
- `package.json` makes this directory the Bun workspace `@ftll/argo`, only so it can declare the Varlock packages `.env.schema` loads and run `env:generate` and `env:audit`. Rust dependencies belong in `Cargo.toml`. Cargo overrides for the crate `argo`, including `argo#generate`, live in the root `turbo.json`, never in a `turbo.json` here.

## API conventions

The API follows Stripe's conventions, snake_case included: paths, JSON fields, query parameters, and error codes are all `snake_case`, so Rust names go on the wire as written and nothing takes a `rename_all`. Only operation ids are camelCase, because they name the TypeScript SDK functions.

- Paths are lowercase nouns under `/api/v1`, `snake_case` when a name needs two words: `/api/v1/billing_portal/sessions`. One module may own several path groups.
- Operations are named with one vocabulary: `list`, `get`, `create`, `update`, `del`, and a verb for an action (`sync`, `signIn`). `GET` changes nothing; an action that writes is a `POST`.
- Every operation sets `op.id`: its path segments after `/api/v1`, then the operation name, in camelCase. `create` on `/api/v1/billing_portal/sessions` is `billingPortalSessionsCreate`; `signIn` on `/api/v1/auth/sign_in` is `authSignIn`. The id names the TypeScript SDK function, so renaming it renames that too.
- Resources are plain typed models with no `object` type tag: every response is typed and nothing is polymorphic. Add a tag only where one payload can carry different resources, such as an outbound event. Collections return `List<Item>`, `{ data, has_more }`, never a bare array. Timestamps are `chrono::DateTime<Utc>`, ISO-8601 on the wire. A singleton such as `/account` has no id.
- A response field that can be empty is `null`, never missing. A response type with an `Option` field says so with `#[schemars(transform = crate::openapi::present)]`, so clients see `name: string | null`.
- A flow that ends in a redirect is a created session carrying `url`, never a verb route.
- An unknown id answers 404 `resource_missing`, so path parameters are `String` and the handler decides. Add that failure to the module's failure enum with the first endpoint that takes an id.
- An endpoint that needs a signed-in customer goes in `Routes::customer` and takes `Caller`. A path's endpoints are either all `customer` or all `open`, because the middleware wraps whole routes.
- Browser redirects answer Auth's `Redirect`: a `307` with `Location`, `Set-Cookie`, and `Cache-Control: private, no-store`. Provider webhooks take the body as `Bytes`, because the signature covers the exact bytes.

## Failures

A failure is part of the API when it **escapes**: when some endpoint can actually return it to a client. Everything else stays inside its module.

- **Escapes** → a variant of the module's failure enum in `errors.rs`, such as `BillingFailure::PlanAlreadyOwned`. The enum derives `thiserror::Error`, whose `#[error("…")]` text is the customer-facing message, and strum's `IntoStaticStr` and `VariantArray` with `#[strum(serialize_all = "snake_case")]`, which make the variant's name its code (`plan_already_owned`) and let the OpenAPI document list every variant. `impl Failure` fixes each variant's status in one `match`. It answers `{ error: { code, message } }`, and no call site writes copy. An endpoint returns `Result<T, Error<BillingFailure>>`, and its module's failures are what the OpenAPI document declares for it.
- **Caught inside Argo and never returned** → a private error type in the module that catches it.
- **A provider error a caller branches on** → a typed enum deriving `thiserror::Error` next to the client, with `#[error(transparent)] Other(#[from] anyhow::Error)` for the rest, like `polar::Error` (`NotFound`, `Rejected`) and WorkOS's `client::Error` (`RateLimited`). Never downcast an `anyhow::Error` to decide what to do.
- **Nobody should see or handle it** → a defect. Return `anyhow::Error` with `.context("what Argo was doing")` at each boundary, and let it reach `?`: `Error<F>` or, for an endpoint with no failures, `Defect` logs the whole chain and answers an empty 500. Only `anyhow::Error` converts with `?`, so a library error takes `.context(…)` first; never `map_err` it into a new error that drops the original.

The test is mechanical: follow the endpoint to its handler. If a failure can leave the handler, it is part of the API. If a caller always catches it, it is not. Failures sharing a status on one endpoint still decode apart by `code`.

Adding a failure makes it public API: changing its name or message changes the client's types. That is the cost that keeps this set small.

## Adding or changing an endpoint

Read the [API conventions](#api-conventions) first. Work in this order and do not skip a step.

1. **Design it**: the resource noun, the operation id, the success model, and exactly the failures it can return.
2. **Declare the types**: wire types in the module's `models.rs`, any new failure as a variant of its enum in `errors.rs`.
3. **Implement `handlers/<endpoint>.rs`** and add the public method to the module's service in `mod.rs`.
4. **Register it in `routes.rs`** with `api_route` and `op.id`, under `customer` when it needs a signed-in customer.
5. **Return failures as their variants**: `return Err(BillingFailure::PlanAlreadyOwned.into())`. Anything nobody should handle is a defect: give it `.context(…)` and let it reach `?`.
6. **Keep `GET` safe.** A read changes nothing in the database or at a provider. If reading would need to write, add an explicit `POST` action.
7. **Run `task generate`** and review the `openapi.json` diff: it is exactly the API change the client sees. Update the route table in `src/lib.rs` and the endpoint tables in `docs/`, then run `task ci`.

Mistakes to refuse:

| Wrong                                                | Right                                                      |
| ---------------------------------------------------- | ---------------------------------------------------------- |
| Editing `openapi.json` or the client's generated SDK | Changing the Rust types and running `task generate`        |
| An error body built by hand in a handler             | Returning a variant of the module's failure enum           |
| Mapping a Polar or WorkOS failure to a new status    | Declaring the failure first                                |
| Authenticating inside a handler                      | Registering the endpoint under `customer`, taking `Caller` |
| `std::env::var("...")` in application code           | A field of `config::Env`, generated from `.env.schema`     |
| A `GET` that reconciles, refreshes, or writes        | A pure `GET` plus an explicit `POST` action                |
| One module calling another's repository              | Calling the other module's public service                  |
| A runtime `sqlx::query("...")` for fixed SQL         | `query!` / `query_as!`, then `task db:prepare`             |

Clippy rejects the environment reads and unchecked queries above, along with
undocumented routes, spawned or blocking work that Lambda would freeze, clocks
other than `chrono::Utc`, and HTTP clients built outside `services::outbound`. The list, with
each rule's reason, is in the root `clippy.toml`.

## Authorization

- There are no local roles. Authentication proves who the customer is; Polar says what they bought and whether repository access is granted. Billing reads that on demand and never stores it. Do not reintroduce a mirror of Polar's answer.
- Starter and Pro grant the same repository; tier affects presentation and support only. `Tier` lists them lowest first, and a higher purchase includes every lower tier.
- Polar owns prices and the repository. The products handler reads each tier's configured product for its price, and billing state reads the repository from the customer's granted benefit; never copy either into code.
- Authentication checks the request origin before resolving the session and fails `RequestOriginInvalid` for request policy. Never turn database or provider failures into permission answers.

## Services and coordination

- `Workos` owns the API client, each application's cached signing keys, and cookie settings. The session cookie only holds web tokens; bearer tokens may come from the web or native application, and verify against the keys of the one their `client_id` names. Build `workos.authkit(origin)` per request; it configures the redirect URI and cookie attributes for that request's public origin. Never keep per-request state on the service.
- The session cookie is shared with the web app's AuthKit middleware. `services/workos/iron.rs` and `authkit.rs` match `iron-webcrypto` and `@workos/authkit-session` byte for byte, and the sealed user keeps the Node SDK's camelCase shape. Changing the seal, the session shape, or cookie attributes signs everyone out of the web app; verify any change against the TypeScript implementation first.
- `Polar` is pinned to API version 2026-10 and exposes only the calls Argo makes, typed as far as Argo reads them. Add a method there rather than calling Polar from a handler, and handle `Failure::NotFound` or `Failure::Rejected` where a handler must.
- Repositories share one lazily connected `PgPool`. After changing a query or `db/schema.sql`, run `task db:prepare` and commit `.sqlx/`: builds check queries against that cache (`SQLX_OFFLINE`, set in `.cargo/config.toml`), a changed query does not compile until it is refreshed, and CI fails when it is stale. Keep explicit transactions around operations that commit together, and never hold one open across a provider call.
- Normal Users reads exclude deleted accounts. Upserts lowercase emails and restore a deleted user with the same email, keeping its id, but only once the email is verified: an unverified match fails so WorkOS retries; an active user with the same email under another WorkOS id is a defect.
- Name spans after the operation, as `#[tracing::instrument(name = "billing.state", skip_all)]`: the module, then the operation in camelCase. Run every SQL statement through `services::database::statement("SELECT users", query)`, which gives it a client span named by its summary and counts it toward the request.
- Telemetry is OpenTelemetry-native and vendor-neutral: only the standard `OTEL_*` variables choose the backend. Never add a vendor SDK or exporter for traces or logs. Sentry is the one exception, for errors only: every `ERROR` event becomes an issue linked both ways to its trace, and Sentry's own tracing stays off. A defect already logs at `ERROR`, so never call Sentry directly. [Telemetry](../../docs/TELEMETRY.md) is the model, the field dictionary, and the rules.
- Record ids, never secrets, tokens, cookies, headers, query strings, or email addresses, as span fields or log fields. The server span already records the route, status, request id, visitor (`enduser.pseudo.id`, `session.id`), `enduser.id`, and the request's SQL and outbound totals. An event is a log record: `tracing::info!(event.name = "...", ...)` inside the operation's span; spans carry no events.
- Call providers through `services::outbound::Http::client`, a traced view of the one client `main` builds and every integration shares, so TLS is set up once per sandbox; take `&Http` in a constructor and pass your timeout. Clippy rejects building a `reqwest::Client` anywhere else.
- Log with `tracing` inside the operation's span, so the record carries its trace. A defect logs itself through `Error<F>` or `Defect`; do not log it again.

## Checks

Turborepo runs the Rust checks natively, through `task ci`. `argo#generate`
writes `openapi.json` by running `src/bin/openapi.rs`, and the client
regenerates from it; CI fails when either is stale. aide is pinned exactly
(`=0.16.0-alpha.4`): read its changelog before upgrading, and regenerate to see
what the upgrade changes. Iterate with `task ci -- --filter=argo`. Argo's checks
also rerun when `flags/manifest.json` changes, because `build.rs` reads it.
`task ci` also checks the Rust dependency graph with `cargo-deny` and
`cargo-shear`; see the root AGENTS.md. Tests, when requested, cover business
logic, not transport or framework wiring.
