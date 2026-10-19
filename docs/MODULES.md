# Argo application modules

Argo uses public application services, private implementations, declared
module dependencies, and an acyclic dependency graph. These structural rules
follow [Spring Modulith's verification model](https://docs.spring.io/spring-modulith/reference/verification.html),
expressed with Rust's module privacy. Argo remains one synchronous application
with one database pool, one HTTP router, and one set of vendor clients.

Cross-module repository access is not allowed. Within a module, ordinary
`use` paths may point upward or sideways; directory depth does not define an
API.

## Public APIs and private code

```text
src/
  lib.rs                         composition root: App, routes, layers
  main.rs                        Lambda entry
  bin/openapi.rs                 writes openapi.json
  openapi.rs                     the OpenAPI document, from the routes
  error.rs                       failures, defects, and their responses
  config.rs                      the environment, typed by env.rs
  modules/<subject>/
    mod.rs                       public service struct, public types and methods
    routes.rs                    the module's endpoints, registered with aide
    models.rs                    wire types
    errors.rs                    the module's failure enum
    handlers/<endpoint>.rs       endpoint implementation
    repository.rs                SQL against owned tables
    <workflow>.rs                private workflows and helpers
  shared/                        shared request and protocol helpers
  services/                      shared infrastructure clients
  middleware/                    security schemes, as axum middleware
  webhooks/                      signed provider deliveries
```

Only the items `mod.rs` marks `pub` are a module's public API; every child
module is private, so the compiler enforces what other modules can reach.
Other modules use only a module's service struct and public types. Only
`src/lib.rs` constructs module services. Middleware and webhooks also consume
public services. Infrastructure never imports application modules.
Repositories remain private database services and never call external APIs.

A public service struct holds the dependencies its operations need, as cheap
clones of shared clients, and its public methods delegate to handlers and
workflows. It does not add forwarding workflows. Construction receives only
the services it needs, never a request. Request data, such as the signed-in
`User` or the public origin a route extracts, is passed to each operation.

Each module registers its own endpoints in `routes.rs`, tagged with its name
in the OpenAPI document. Users has no HTTP endpoints. Webhooks remain an
independent provider group, excluded from the browser client.

## Ownership and dependencies

The table below defines the allowed dependencies and table ownership.
Each table has one module that reads and writes it. Other modules receive plain
results from public operations, never query builders or repositories.

| Module  | Owns                                                               | Tables  | Allowed module dependencies |
| ------- | ------------------------------------------------------------------ | ------- | --------------------------- |
| Users   | Identity and deletion state                                        | `users` | None                        |
| Auth    | Sign-in, callback, sign-out, current customer                      | None    | Users, Billing              |
| Account | Signed-in customer and dashboard flag                              | None    | Users                       |
| Billing | Polar customers, products, checkout, portal, purchases, and access | None    | Users                       |
| Signals | Client traces, logs, and errors, relayed to their backends         | None    | None                        |

```mermaid
graph TD
  Account --> Users
  Auth --> Users
  Auth --> Billing
  Billing --> Users
```

Users excludes deleted accounts from normal lookups. Soft deletion keeps the id
Polar knows the customer by, and a returning sign-up with the same email
restores the latest such row instead of creating a new one, once that email is
verified. Deleted rows hold
no email against anyone else.

Billing stores nothing. Polar is the record of purchases and repository access,
keyed by the local user id as the external customer id, and Billing reads it on
demand. The sign-in callback, the WorkOS webhook, and a native app's first
bearer request all store the user, then ask Billing to create their Polar
customer: whichever arrives first creates it, and the others find it done. The webhook also asks Billing to copy an email
or name change to it. There is no
local authorization beyond authentication: what a customer may clone is
whatever Polar has granted. See [billing](./BILLING.md).

## Transactions

The composition root builds infrastructure once, then Users, then Billing,
then Auth, then the remaining modules. Repositories share the one lazily connected `PgPool`.
Do not open another pool in a module.

Keep explicit `sqlx` transactions around operations that commit together, and
pass the transaction to the repository methods that must share it. No module
holds a transaction open across a provider call. Billing calls Polar outside
any transaction and writes nothing locally.

## Review and validation

Review every changed source file against the ownership and dependency table.
The same boundaries apply to `use` paths, re-exports, and fully qualified
paths. Never widen a module's privacy (`pub(crate)` on a private child, a
`pub use` of a repository) to reach across a module boundary.

SQL belongs to the owning repository. Cross-module queries use public
operations. Database permissions are unchanged. Rust's module privacy enforces
the public APIs, and ast-grep rules in `services/argo/ast-grep/rules/` enforce the
dependency table and the `services/` and `shared/` boundaries on every
`task ci`. The rest is review.

Run `task ci`, which regenerates the OpenAPI document and the client, and runs
Argo's formatting, clippy, type check, and tests with the client checks.
Those checks do not establish module isolation beyond privacy, runtime
rollback, or concurrency correctness.
