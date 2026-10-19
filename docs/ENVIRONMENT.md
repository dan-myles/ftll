# Environment contract

This is the authoritative runbook for runtime configuration and secrets.

## Sources and ownership

Varlock declares types, sensitivity, defaults, and AWS Parameter Store sources.
Alchemy owns generated database credentials and deployment state. Never copy a
PlanetScale URL into Parameter Store or a local outputs file.

| Owner               | Contract and delivery                                                                                   |
| ------------------- | ------------------------------------------------------------------------------------------------------- |
| `scripts/src/aws`   | Interactive Parameter Store CLI for declared keys using explicit AWS credentials                        |
| `infra/.env.schema` | Provider credentials, PostHog and Sentry management configuration, deployment options, imported sources |
| `apps/web`          | Application origin, WorkOS, telemetry, and Sentry settings in `.env.schema`                             |
| `apps/native`       | The app's variant, origin, WorkOS client, telemetry, and Sentry settings, all public, in `.env.schema`  |
| `services/argo`     | Generated Rust `Env` for the database, auth, billing, flags, telemetry, and errors                      |

Web, Argo, and the native app each keep all declarations, defaults, and
literal AWS sources in one app-local `.env.schema`, without root or package imports. Their AWS plugins
use the default credential chain in `us-east-1`. Explicit Varlock loads resolve
AWS sources. Web's generated types describe `process.env`, which the
frontend stack fills completely: Web applies no schema defaults or derivations. Argo's generated Rust `Env`
(`services/argo/src/env.rs`, from `@generateRustEnv`) is only the typed shape:
it carries no defaults, so the deploy resolves every Argo value and Argo's
`config::load()` reads them from the process environment. Code generation does
not fetch secrets.

Every deployed Rust service declares its schema's Varlock packages in its own
`package.json`, so `services/argo` is also the Bun workspace `@ftll/argo`:
its `env:generate` and `env:audit` scripts run through Turborepo like every
app's, and Varlock resolves the AWS plugin from its `node_modules`.
Frontend binds Web's public origin. Backend derives public URLs from requests.
Both stacks deliver their app's stored secrets; see [secret delivery](#secret-delivery).

Argo owns its runtime Polar inputs; packages declare no environment.

There is no root shared env file. Infra and the secrets CLI declare their own AWS bootstrap inputs. Credentials still come from Task, the
operator, or CI; schema declarations do not store credentials.

Imports use explicit `pick` lists. Declare each plugin in the workspace loading
it, not just a root catalog.

## Accounts, stages, and credentials

FTLL Development and FTLL Production are separate accounts in
FTLL's own AWS organization; staging gets its own account when it is needed. Keep
application resources and secrets out of the management account. Developers
sign in through Identity Center with 12-hour `AdministratorAccess` sessions;
CI deploys with an IAM user's access key; see
[CI delivery](./DEPLOYMENTS.md#ci-delivery) and
[AWS organization](./DEPLOYMENTS.md#aws-organization).

`STAGE` selects both the Alchemy stage and its AWS account. `prod` uses the
`ftll-prod` AWS CLI profile, `staging` uses `ftll-staging` once that
account exists, and every
other stage, including the default, uses `ftll-dev`. `task aws:login`,
`task aws:bootstrap`, `task aws:secrets`, `task dev`, `task deploy`, and
`task deploy:remove` accept it:

```sh
task aws:login STAGE=prod
task deploy STAGE=prod -- --dry-run
```

Alchemy ignores `AWS_PROFILE` and reads only `AWS_ACCESS_KEY_ID` and
`AWS_SECRET_ACCESS_KEY` or its own stored profiles, so the Alchemy tasks export
the selected profile's SSO session keys with `aws configure export-credentials`
before starting. Varlock, the AWS CLI, and Alchemy then share one account. When
keys are already present, as in CI, the tasks use them unchanged. An
expired session fails before Alchemy starts; rerun `task aws:login` with the
same `STAGE`.

Without `STAGE`, Task uses `$ALCHEMY_STAGE`, then your username, and exports the
result as `ALCHEMY_STAGE` for every Alchemy command, so dev, deploy, and remove
target the same stage. The same stack name and stage target the same state in the selected backend.
Use distinct `--stage` values when separate resources are desired.

`task install FROZEN=true` and `task env:generate` need no provider credentials.
Code generation emits types/config definitions, not resolved secret values.

## Deployment configuration

`infra/.env.schema` generates `infra/env.generated.ts` directly in the workspace
root. Both stack entrypoints read it through `#infra/env.generated.ts`; infra
has no `src/` directory.

Infra scripts use native Alchemy. `STACK=backend|frontend` selects a stack;
every command defaults to both. `task dev` runs both through Turborepo and starts
frontend once backend's persisted URL points at its local Argo; when starting
them separately, start backend first and wait for its outputs, then frontend with
the same `STAGE`. Frontend reads the backend's persisted URL through a typed stack handle.
References are snapshots at
plan time, so restart/replan frontend if the backend URL changes.

Frontend owns the public Router and injects its generated URL into Web. Backend
needs no frontend origin input.

| Variable                                            | Source or purpose                                                                      |
| --------------------------------------------------- | -------------------------------------------------------------------------------------- |
| `AWS_REGION`                                        | Required host-supplied region, e.g. `us-east-1`                                        |
| `APP_DOMAIN`, `APP_DOMAIN_CERTIFICATE_ARN`          | Optional: the account's domain and its ACM certificate in `us-east-1`                  |
| `CLOUDFLARE_ZONE_ID`, `CLOUDFLARE_ACCOUNT_ID`       | Optional: the domain's Cloudflare zone and account, for its DNS records                |
| `CLOUDFLARE_API_TOKEN`                              | Optional: a token with Zone, DNS, Edit on that zone; all five domain inputs or none    |
| `AWS_PROFILE`                                       | AWS CLI and Varlock profile, set by tasks from `STAGE`                                 |
| `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`        | Exported by tasks from the SSO profile; in CI, the CI IAM user's access key            |
| `PLANETSCALE_ORGANIZATION`                          | Required host-supplied organization slug, `ftll`                                       |
| `PLANETSCALE_API_TOKEN_ID`, `PLANETSCALE_API_TOKEN` | Required host-supplied provider credentials                                            |
| `AXIOM_ORG_ID`, `AXIOM_TOKEN`                       | Required host-supplied Axiom organization and personal token                           |
| `POSTHOG_API_HOST`, `POSTHOG_PROJECT_ID`            | Required management API host, e.g. `https://us.posthog.com`, and the account's project |
| `POSTHOG_PERSONAL_API_KEY`                          | Host-supplied key scoped to that project; every deploy publishes flags                 |
| `AXIOM_POLYLANE_NOTIFIER_ID`                        | Optional: the notifier Polylane adds to production's monitors                          |
| `SENTRY_ORG`, `SENTRY_TEAM`                         | Required host-supplied organization and team slugs, `ftll` and `ftll`                  |
| `SENTRY_AUTH_TOKEN`                                 | Required host-supplied internal integration token                                      |
| `HOOKDECK_API_KEY`                                  | Required host-supplied API key of the account's Hookdeck project                       |
| `ALCHEMY_STAGE`                                     | Alchemy stage; Task exports `STAGE` here and defaults `STAGE` to it, then `$USER`      |
| `TAILNET_HOST`                                      | This machine's Tailscale name; `task dev` exports it for the frontend's `tailnet` URL  |
| `ALCHEMY_DEV`                                       | Native Alchemy development configuration                                               |

Alchemy's PlanetScale provider reads all three from the process environment,
so export them before `task dev` or `task deploy`, including `PLANETSCALE_ORGANIZATION=ftll`;
a schema default would never reach it. The token must be organization-level so
it can manage the `ftll` database's branches and roles. Alchemy's Axiom
provider likewise reads `AXIOM_ORG_ID` and `AXIOM_TOKEN`, a personal access
token that can create datasets and API tokens, to manage each stage's
telemetry datasets and ingest tokens. Both stacks use it: the backend declares
the datasets and Argo's token, and the frontend declares Web's token.

The Sentry inputs are also host-supplied, because Sentry's Vite plugin reads
`SENTRY_ORG` and `SENTRY_AUTH_TOKEN` from the process environment while Alchemy
builds Web in that process. The repository's Sentry provider
(`infra/providers/sentry.ts`) creates each stack's project with the token, and
Web's build uploads its source maps with it, to the project the frontend stack
names in `SENTRY_PROJECT`. Never supply `SENTRY_PROJECT` yourself. Every stage needs
them, because every stage declares its projects.

The frontend Router serves generated CloudFront URLs, and each stage its
account's [custom domain](./DEPLOYMENTS.md#custom-domain) first. See
[cloud routing and TLS](./DEPLOYMENTS.md#cloud-routing-and-tls).

## Web build and runtime

Only Web declares required, public, dynamic `APP_ORIGIN`. Infra injects it without
baking it into build artifacts:

| Mode              | Web's `APP_ORIGIN`                                           |
| ----------------- | ------------------------------------------------------------ |
| Local development | The emulated Router's `http://localhost:<port>`, 9500 upward |
| Production        | `https://<APP_DOMAIN>`, such as `https://example.com`        |
| Development cloud | `https://<stage>.<APP_DOMAIN>`, such as a preview's          |
| Without a domain  | The frontend Router's generated CloudFront URL               |

Each is the Router's own `url`, so local development routes exactly like cloud.
Concurrent worktrees need only separate stages; each Router gets its own local
port, and the WorkOS development application allows `http://localhost:*`
callbacks:

```sh
task dev STAGE=feature-a
```

Cloud deployment needs no public-origin input; each account's
[custom domain](./DEPLOYMENTS.md#custom-domain) names its stages:

```sh
task deploy STAGE=feature-a
```

Frontend gives the Router the same stage's backend output. `AWS.Website.Router`
forwards `/api/*` to it without rewriting the path, overwriting forwarded host and
scheme while preserving the browser's Origin. Browser calls use their own origin;
SSR uses `APP_ORIGIN` and therefore reaches the same route. No credentialed cross-origin API access is added.

The frontend stack binds `WORKOS_REDIRECT_URI` to
`${APP_ORIGIN}/api/v1/auth/callback`. Argo declares neither variable: its
`shared::origin` resolves forwarded host and scheme for AuthKit, CSRF, and
Polar returns. AuthKit is configured per request with the public origin.
Malformed or ambiguous metadata answers `RequestOriginInvalid` (403). Direct Function URL calls use their
own origin and remain available to bearer clients. Forwarded headers are not
caller authentication; browser cookie flows use the frontend and host-only cookies.

Standalone Web hosts must supply `APP_ORIGIN` and route `/api` to Argo themselves.
Web builds need neither origin nor runtime credentials. `awsParam()` values
arrive through [secret delivery](#secret-delivery), and the frontend stack binds
every other value.

Register the frontend's output URLs manually in the appropriate WorkOS application:

- `callback`: `<origin>/api/v1/auth/callback`, as an allowed redirect URI.
- `logout`: `<origin>/`, as an allowed logout return URI.
- Use `<origin>/api/v1/auth/sign_in` for initiate-login configuration and `<origin>/`
  for homepage configuration where required.

Production registers its domain's exact URLs. The development environment
registers one wildcard that covers every stage under its domain, so a new
preview needs no registration of its own; WorkOS matches a wildcard in the
leftmost label, one level deep:

- `https://*.preview.example.com/api/v1/auth/callback` as a redirect URI
- `https://*.preview.example.com/` as a logout return URI

A stage without a domain uses its generated CloudFront hostname: register it
exactly, never a wildcard covering other tenants' CloudFront distributions,
and again for a replacement distribution. Login cannot succeed until its callback is registered.
Local origins belong in the development WorkOS application, never production.
The actual sign-out endpoint is `/api/v1/auth/sign_out`; no `signed-out` route exists.
Other devices reach a local stack over [Tailscale](#local-development-over-tailscale)
or use a deployed development origin.

### Local development over Tailscale

The emulated Router listens on every interface, so your other devices on your
tailnet can open a local stack on this machine's Tailscale name. While
Tailscale is connected, `task dev` exports that name as `TAILNET_HOST`, and the
frontend stack adds a `tailnet` output beside `url`, such as
`http://laptop.tail1234.ts.net:9500`. Pages and `/api` need nothing else: Argo
derives the sign-in callback from the request's forwarded host, and sets
`Secure` cookies only over HTTPS.

Sign-in needs the callback registered once in the development WorkOS
application, which allows a subdomain wildcard but no port wildcard outside
`localhost`:

- `http://*.<tailnet>.ts.net:9500/api/v1/auth/callback` as a redirect URI
- `http://*.<tailnet>.ts.net:9500/` as a logout return URI

Use your tailnet's name, the part of `TAILNET_HOST` before `.ts.net`, and add
the same pair for each further Router port you sign in on. The tailnet is
private and plain HTTP travels inside WireGuard, but the page is not a secure
context, so browser APIs that require one, such as the clipboard, service
workers, and `crypto.subtle`, are unavailable there. The Router also answers
on your local network.

## Native app

`apps/native/.env.schema` declares what the app reads, and Metro compiles each
value into the bundle, so every key is public and nothing sensitive is ever
declared there. App code reads them through `ENV` from its generated
`src/env.generated.ts`, never `process.env`.

| Key                       | `task native`                              | EAS build                                   |
| ------------------------- | ------------------------------------------ | ------------------------------------------- |
| `APP_VARIANT`             | The schema's `development`                 | The build profile, in `eas.json`            |
| `APP_ORIGIN`              | The stage's `tailnet` or `url` output      | Production's environment, or the PR's stage |
| `APP_RELEASE`             | The checkout's commit, `-dirty` if changed | The commit being built                      |
| `WORKOS_NATIVE_CLIENT_ID` | The stage account's Parameter Store        | The build's EAS environment                 |
| `SENTRY_DSN`              | The stage's `native.dsn` output            | The build's EAS environment                 |
| `SENTRY_ENVIRONMENT`      | The stage                                  | `prod`, or the pull request's stage         |
| `TRACE_VIEW_URL`          | The stage's `native.traceView` output      | The build's EAS environment                 |
| `EAS_PROJECT_ID`          | The schema, once `eas init` has created it | The schema                                  |

`task native:env` prints the stage's values as `KEY=value` lines: it reads the
frontend's persisted outputs with `infra/frontend/native.ts`. `task native`,
`native:ios`, `native:android`, and `native:eas` sign in to the stage's AWS
account like `task dev`, export those lines, and run Expo or the EAS CLI. The
client ID is the same `WORKOS_NATIVE_CLIENT_ID` parameter Argo reads, through
`awsParam()` with `@tag(aws)`. EAS builders have no AWS credentials: a value
set in a build's EAS environment overrides the schema's source, so Varlock
never calls AWS there.

With an Expo project and token in the deploy's inputs (`EAS_PROJECT_ID`,
`EXPO_TOKEN`), the frontend stack writes the account's values into the EAS
environment its builds read: `production` from `prod`, with its `APP_ORIGIN`
and `SENTRY_ENVIRONMENT`, and `preview` from every development stage in the
cloud. Alongside the app's own keys it writes `SENTRY_ORG`, `SENTRY_PROJECT`,
and, as a secret only builds read, the deploy's `SENTRY_AUTH_TOKEN`, which
Sentry's build tools use to upload source maps. A pull request's build passes
its stage's `APP_ORIGIN`, `APP_RELEASE`, and `SENTRY_ENVIRONMENT` on top (see
[pull request previews](./DEPLOYMENTS.md#pull-request-previews)).

Each WorkOS environment's native application allows its variants' callbacks:

- `ftll-dev://auth/callback` and `ftll-preview://auth/callback` as redirect
  URIs in Development, `ftll://auth/callback` in Production
- the same schemes' `auth/signed-out` as sign-out URIs

## Database and Argo runtime

Alchemy owns database credentials, stage branches, and schema gating. See
[database lifecycle](./DEPLOYMENTS.md#database-lifecycle-and-migrations) for
branches, role permissions, and Atlas behavior. Never store a PlanetScale URL in
Parameter Store or adopt a role whose one-time password is unavailable.

`DATABASE_URL` is declared in Argo's schema. The backend stack binds the pooled
URL of the stage's Argo role into the Lambda environment, and into Argo's local
process under `task dev`. No URL is stored in Parameter Store or public stack
outputs.

Argo validates its configuration with `config::load()` at cold start and fails
to start when a value is missing or malformed. Runtime apps do not read
Parameter Store.

## Argo telemetry

Argo exports traces and logs over OTLP/HTTP (protobuf) with the Rust
OpenTelemetry SDK, configured only by the standard `OTEL_*` variables, so any
OTLP backend plugs in without code changes. Deployed stages send both to
Axiom: every stage writes to its account's shared pair of datasets, in its
account's organization (`AXIOM_ORG_ID`): `ftll-production-traces` and
`-logs` for `prod`, `ftll-development-traces` and `-logs` for every
Development account stage, cloud or local. The backend stack declares the pair, mints the stage's own ingest-only
token scoped to it, and binds every variable below except `OTEL_SERVICE_NAME`.
Removing a stage deletes its token, never the shared pair. The pair holds the
whole system's telemetry, since Axiom shows a trace only within one dataset;
`deployment.environment.name` and `deployment.name` tell stages apart.

| Variable                             | Purpose                                                                                                                          |
| ------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------- |
| `OTEL_EXPORTER_OTLP_ENDPOINT`        | Base OTLP/HTTP URL for every signal; Argo appends `/v1/traces` or `/v1/logs`. For single-endpoint backends such as Honeycomb.    |
| `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT` | Full traces URL, used as written instead of the base URL. The stack sets its account's Axiom traces dataset.                     |
| `OTEL_EXPORTER_OTLP_LOGS_ENDPOINT`   | Full logs URL, used as written instead of the base URL. The stack sets its account's Axiom logs dataset.                         |
| `OTEL_EXPORTER_OTLP_HEADERS`         | Sensitive headers every signal sends: comma-separated `key=value` pairs, percent-encoded. The stack sets the Axiom ingest token. |
| `OTEL_EXPORTER_OTLP_TRACES_HEADERS`  | Headers only traces send, overriding shared keys. The stack sets `x-axiom-dataset` to the traces dataset.                        |
| `OTEL_EXPORTER_OTLP_LOGS_HEADERS`    | Headers only logs send, overriding shared keys. The stack sets `x-axiom-dataset` to the logs dataset.                            |
| `OTEL_SERVICE_NAME`                  | Service identity. Defaults to `argo` when unset.                                                                                 |
| `OTEL_RESOURCE_ATTRIBUTES`           | Resource attributes in the same `key=value` form. The stack sets the environment, version, commit, and repository.               |

A signal with neither its own URL nor the base URL is not exported; with none,
logs only reach stdout, so a local `cargo run` needs no collector. Every span
and log also carries the SDK's identity and, in Lambda, the function's name,
version, instance, memory, and region.

Lambda freezes the sandbox once a response is returned, so nothing is exported
in the background. Finished spans and log records are batched, and after each
invocation lambda_runtime's `OpenTelemetryLayer` flushes both with a one-second
budget each, after the response has been sent and before the sandbox freezes.
Collector outages do not change the API response; telemetry may be lost when
the budget expires.

Incoming `traceparent` context is continued. Each request's server span is
named after its route (`GET /api/v1/billing`) and records the method, route,
path, user agent, request id, response status and size, the visitor and
signed-in customer, the Lambda invocation id and cold start, and how many SQL
statements and outbound calls the request made and for how long; a 5xx fails
it. Operations add child spans named after them, and each SQL statement and
call to WorkOS, Polar, or PostHog adds a client span. Events are log records
carrying the trace and span they were written in, never span events. Argo
never records query strings, headers, cookies, or email addresses, and never
sends its `traceparent` to the providers it calls. It also relays the
browser's telemetry. [Telemetry](./TELEMETRY.md) documents every attribute.

## Web telemetry

Web's server exports traces of the pages it renders, and its errors as log
records, over OTLP/HTTP (protobuf) with the OpenTelemetry JS SDK, which reads
the standard variables itself. The frontend stack sends them to the stage's
datasets, which the backend stack publishes as outputs, with an ingest-only
token of Web's own scoped to them. The browser's telemetry goes through Argo's
relay and needs no variables. Web declares these optional variables in
`apps/web/.env.schema`:

| Variable                             | Purpose                                                                                                            |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------------------ |
| `OTEL_EXPORTER_OTLP_ENDPOINT`        | Base OTLP/HTTP URL; the SDK appends `/v1/traces` or `/v1/logs`. A signal with neither URL is not exported.         |
| `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT` | Full traces URL, used as written. The stack sets the stage's Axiom traces dataset.                                 |
| `OTEL_EXPORTER_OTLP_LOGS_ENDPOINT`   | Full logs URL, used as written. The stack sets the stage's Axiom logs dataset.                                     |
| `OTEL_EXPORTER_OTLP_HEADERS`         | Sensitive headers, in Argo's form. The stack sets Web's Axiom ingest token.                                        |
| `OTEL_EXPORTER_OTLP_TRACES_HEADERS`  | Headers only traces send, overriding shared keys. The stack sets `x-axiom-dataset` to the traces dataset.          |
| `OTEL_EXPORTER_OTLP_LOGS_HEADERS`    | Headers only logs send, overriding shared keys. The stack sets `x-axiom-dataset` to the logs dataset.              |
| `OTEL_SERVICE_NAME`                  | Service identity. Defaults to `web` when unset.                                                                    |
| `OTEL_RESOURCE_ATTRIBUTES`           | Resource attributes in the same `key=value` form. The stack sets the environment, version, commit, and repository. |

Every document request gets one server span named after its route
(`GET /dashboard/`), which ends when the response is ready, so its duration is
the time to first byte. It records the method, route, path, user agent,
status, cold start, the visitor, and the signed-in customer; a 5xx fails it,
and a page no route matched keeps the method as its name. A render span covers
the render before the response, and every outgoing `fetch` adds a client span:
Argo's API, which continues the page's trace, and WorkOS's session refresh.
Only requests to `APP_ORIGIN` carry `traceparent` and the visitor in
`baggage`, so third parties never see either. Pages are never cached, since
each carries its own trace and visitor. Web never records query strings,
headers, cookies, or email addresses.

Lambda freezes the sandbox once the response stream ends, so export starts
when the server span ends and runs while the page streams. The stream closes
only after it finishes, within one second, so a page is delayed only when
exporting outlasts streaming. Browser navigations after the first page call
`/api` directly, so Argo traces them and Web does not. Under `alchemy dev`,
Bun's `fetch` publishes no Undici events, so local traces have no client spans.

## Error reporting

Argo and Web each report errors to their own Sentry project, split like
every vendor by AWS account: `prod` reports to `ftll-argo` and
`ftll-web`, and every Development account stage shares
`ftll-argo-development` and `ftll-web-development`, filing its
issues under its own environment. Both schemas declare the same
optional, public variables, and each stack binds them:

| Variable             | Purpose                                                                                    |
| -------------------- | ------------------------------------------------------------------------------------------ |
| `SENTRY_DSN`         | The project's DSN, from the `Sentry.Project` the stack declares. Unset reports nothing.    |
| `SENTRY_ENVIRONMENT` | The environment issues are filed under: the stage.                                         |
| `SENTRY_RELEASE`     | The commit the stack deployed; the browser also reports it as its `service.version`.       |
| `TRACE_VIEW_URL`     | The trace viewer's URL for one trace, with `{trace_id}` in it, which every issue links to. |

Sentry records errors only; traces and logs stay with the OTLP backend, and
each issue is linked both ways to the trace it happened in (see
[telemetry](./TELEMETRY.md#errors-and-sentry)). In Argo, every `ERROR` event
becomes an issue, and the `INFO` and `WARN` events before it become
breadcrumbs. Web's server reports uncaught errors, and leaves outgoing
requests and their trace headers to OpenTelemetry. The browser reports errors
that reach a route's error screen through Argo's relay, since ad blockers drop
requests to Sentry, and reads its settings from meta tags that the server
renders, so the build stays free of configuration. A DSN is public by design.

## Secret shape

The same names exist independently in every configured application account.

Every runtime value a person sets lives in Parameter Store, whether or not it
is sensitive, so each has one source per account and no schema repeats it.
Values the stacks create or derive (`DATABASE_URL`, `APP_ORIGIN`,
`WORKOS_REDIRECT_URI`, `SENTRY_*`, `OTEL_*`, `TRACE_VIEW_URL`,
`POLAR_CUSTOMER_TAG`) are never stored. Schemas declare
each key they read, with its type and description, and point stored ones at
AWS with `awsParam()`.

Web and Argo use one standard-tier `SecureString` parameter per variable,
encrypted with the AWS-managed `aws/ssm` key, so storing them costs nothing.
Both schemas set `namePrefix="/ftll/"` in `@initAws`, so
`POLAR_ACCESS_TOKEN=awsParam()` reads the parameter `/ftll/POLAR_ACCESS_TOKEN`;
explicit names such as `awsParam("POLAR_ACCESS_TOKEN")` resolve under the same
path. Parameters are shared by reference, without package or app prefixes. A
standard parameter holds at most 4 KB.

Argo requires these individual parameters:

- `WORKOS_WEB_CLIENT_ID`, `WORKOS_COOKIE_NAME`, `WORKOS_WEB_API_KEY`,
  `WORKOS_COOKIE_PASSWORD`
- `WORKOS_NATIVE_CLIENT_ID`, the client ID of the WorkOS environment's native
  application, whose bearer tokens Argo accepts beside the web application's
- `HOOKDECK_SIGNING_SECRET`, the account's Hookdeck project signing secret
- `POLAR_ACCESS_TOKEN`, `POLAR_SERVER`, `POLAR_PRODUCT_STARTER`, `POLAR_PRODUCT_PRO`
- `POSTHOG_PROJECT_TOKEN`, `POSTHOG_HOST`

Web shares `WORKOS_WEB_CLIENT_ID`, `WORKOS_COOKIE_NAME`, `WORKOS_WEB_API_KEY`,
and `WORKOS_COOKIE_PASSWORD` with Argo by referencing the same parameters. The server entry configures AuthKit directly from generated
`WORKOS_WEB_CLIENT_ID`, `WORKOS_WEB_API_KEY`, cookie settings, and callback URL.
No SDK env aliases are needed.

Store each provider's public values beside its key from the same provider
environment: `production` as `POLAR_SERVER` in the prod account and `sandbox`
in the others, the product ids of that Polar environment, and the client ID of
the WorkOS environment whose API key the account holds, for both its web and
native applications.
Database, telemetry, and error inputs are not stored secrets: the stacks bind
`DATABASE_URL`, the `OTEL_*` variables from the stage's Axiom datasets and
the ingest tokens each stack mints at deploy time, `SENTRY_DSN`
and `SENTRY_ENVIRONMENT` from each stack's Sentry project and stage, and
`POLAR_CUSTOMER_TAG` from the stage everywhere but production (see
[billing](./BILLING.md#customers)).

Populate these names in each target account using `task aws:secrets` before
deploying or starting `task dev`.

## Secret delivery

Every `awsParam()` key also carries `@tag(aws)`, which marks it as a stored
secret for infra to deliver. During `task deploy` and `task dev`, each stack
runs `secrets()` from `infra/lib/secrets.ts`, which loads the app's schema with
a per-app filter:

```sh
# Web: only stored secrets; the frontend stack binds every other value.
varlock load --format json --filter "#aws" --skip-cache --path apps/web/.env.schema
# Argo: every value except the database URL the deploy creates.
varlock load --format json --filter "!DATABASE_URL" --skip-cache --path services/argo/.env.schema
```

Varlock resolves the selected keys, reading stored values from the stage
account's Parameter Store with the deploy identity's AWS credentials, and the
stack passes them to the app's Lambda environment as `Redacted` values beside
the values the deploy creates, such as `DATABASE_URL` and `APP_ORIGIN`. The
filter keeps Varlock from validating those created values, which do not exist
yet; the app validates the full set at startup. Plans and CI logs show every secret as
`(redacted)`, and a missing or invalid secret stops the deploy with Varlock's
summary, values hidden.

`task dev` delivers the development account's secrets the same way; the step
always reads the real account, never the local emulator. Delivered values live
in the Lambda configuration and Alchemy's state, so rotating a secret means
`task aws:secrets` followed by a redeploy, or a `task dev` restart. Adding a value
needs only `awsParam()` with `@tag(aws)` in the app schema and a parameter in
each account; infra needs no change.

Code changes do not delete stored values; remove them with `task aws:secrets` once
no deployed revision needs them.

`task aws:secrets` opens an interactive menu against the confirmed AWS account. It
discovers `awsParam()` declarations and lists every parameter under their
`namePrefix` path, so it can fill missing values, update, reveal, add, or delete
parameters. Values are entered hidden, across multiple lines, or read from a
file, and stored exactly as entered. Parameters under the path but no longer
declared are listed as undeclared so they can be removed. Deletion is immediate
and has no recovery window. Exiting after a change validates stored values with
Varlock. The CLI needs `ssm:GetParametersByPath`, `ssm:PutParameter`, and
`ssm:DeleteParameter` on the path, plus `kms:Decrypt` and `kms:Encrypt` through
`aws/ssm`. Stored keys are never renamed automatically. Source credentials must
remain available until dependent resources are removed.

`POSTHOG_PROJECT_TOKEN` and `POSTHOG_HOST` are stored parameters that Argo's flag
service reads.
Deployment-only `POSTHOG_API_HOST`, `POSTHOG_PROJECT_ID`, and
`POSTHOG_PERSONAL_API_KEY` are declared in `infra/.env.schema`. The Argo stack
gives its schema Action the owner role's URL itself; Argo never receives it.
Every deploy's `EnsureFlags` Action uses the three PostHog values to create
missing manifest flags in its account's project. Each AWS account pairs with
one PostHog project, like its WorkOS environment: the Development account and
local deploy credentials use the development project, and the Production account
and CI's `production` environment the production one. Store the project's
runtime token beside it, and scope the personal key to that project alone.
PostHog owns flag targeting and rollout.

## State and tooling boundaries

See [deployment state](./DEPLOYMENTS.md#state) for the native AWS backend and
state operations. Public outputs contain no database URLs or credentials.

Standalone tools take explicit inputs rather than reading deployment state:

```sh
DATABASE_URL="$BRANCH_URL" task db:migrate
```

`db:migrate` takes a role URL from the PlanetScale dashboard or `pscale`.

Supply a branch URL securely without committing it.

Never copy `.alchemy`, local environment files, state, or
credentials into Git.

## Changing a variable

1. Declare type, sensitivity, and ownership in the source contract.
2. For Web, Argo, and the native app, put external secret sources directly in the app's `.env.schema`.
   Packages declare no environment.
3. Add the consuming workspace's dependency and explicit runtime binding or
   environment assignment. Never forward the deployment environment wholesale.
4. Run `task env:generate`. Do not hand-edit generated modules.
5. Update matching parameters in each account when authorized, keeping each
   parameter named after its variable.
6. Update all affected runbooks, package docs, and inline descriptions.
7. Run `task env:audit` and `task ci`.

For removal, stop consumers before deleting the schema key and stored value.
After rotation, redeploy the affected apps to refresh runtime bindings; restart local development.
Regenerate infra's environment module when changing Effect or
`varlock-effect-plugin`, and Web's `src/env.generated.d.ts` and Argo's
`src/env.rs` when changing Varlock. In infra, `yield* generated` loads the
environment and converts configuration failures to defects automatically; callers
do not need `Effect.orDie`. The generated `config` export retains typed failures
for callers that need to handle them. Empty required inputs fail configuration
loading. See [technology](./TECHNOLOGY.md) for dependency versions.
