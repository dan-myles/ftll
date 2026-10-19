# Web application

TanStack Start owns SSR and routes. Product data and billing use the `api`
table from `@ftll/client`; WorkOS AuthKit owns sessions.

## Development

Complete [onboarding](../../docs/SETUP.md), then run `task dev`: it starts the
backend, and starts Web once the backend's API URL is saved, on the same stage. Web's stack lives in `infra/frontend/index.ts`;
`task deploy STACK=frontend STAGE=<stage>` reads that stage's deployed backend.

Open the frontend's `url` output: the locally emulated Router serves Web and
routes `/api` to Argo exactly as CloudFront does in cloud. Another worktree needs
only a distinct stage; its Router gets its own local port. Restart frontend if
the backend URL changes. Infra delivers Web's `@tag(aws)` secrets from the
stage's AWS account.

## Environment

`apps/web/.env.schema` is the only Web env file. It declares application inputs
and WorkOS settings directly, including raw AWS secret references, and generates
TypeScript types for `process.env` in `src/env.generated.d.ts`; never edit
generated output. Server code reads `env` from `node:process` as the frontend
stack injected it, with no defaults applied, and the server entry passes the
WorkOS settings directly to AuthKit before accepting requests.

Infra injects Web's `APP_ORIGIN` from the Router's URL: the generated CloudFront
URL in cloud, and the emulated Router's local port under `alchemy dev`. Browser
calls use their own origin; SSR uses `APP_ORIGIN`, so both reach Argo through the
Router's `/api` route. Vite has no proxy. Argo derives public URLs from those
requests. Register the frontend output URLs with WorkOS per stage.

`bun run build` needs neither an origin nor runtime credentials. Configuration is
not baked into artifacts. Web imports no package env files.

`src/lib/telemetry.ts` traces each server-rendered page with OpenTelemetry:
a server span named after the route that ends at the first byte, the render,
and a client span for every `fetch`, Argo's API and WorkOS's session refresh
included. Only calls to `APP_ORIGIN` carry `traceparent` and the visitor, so
Argo continues the page's trace. `src/lib/visitor.ts` issues the visitor
cookies. In the browser, `src/lib/browser.ts` traces each click, navigation,
and page load with every request it makes, and reports Web Vitals, all
through Argo's relay. The frontend stack sends the server's telemetry to the
stage's Axiom datasets; see [telemetry](../../docs/TELEMETRY.md) and
[Web telemetry](../../docs/ENVIRONMENT.md#web-telemetry).

Sentry reports errors from the server and the browser to the `ftll-web`
project (`ftll-web-development` in the Development account), each linked to its trace by `link` from `@ftll/telemetry/errors`. The server starts it
in `src/server.ts`, and `src/lib/page.ts` renders what the browser needs into
the page as meta tags; `src/lib/sentry.ts` starts the browser SDK from them,
and the router reports what reaches an error screen. A deploy's build uploads source maps to the
project the frontend stack declares, which it names in `SENTRY_PROJECT`; any
other build uploads nothing.

Follow [environment delivery](../../docs/ENVIRONMENT.md) for generation,
secret ownership, and rotation, and [deployments](../../docs/DEPLOYMENTS.md)
for stage lifecycle.

## Providers

`src/router.tsx` configures the API client, creates a request-scoped query cache
with `createApi`, renders `QueryClientProvider` inside AuthKit, and wires SSR
hydration and cleanup. The client package owns request execution. Application data is not
persisted to browser storage. See the [SDK guide](../../packages/client/README.md).

## Authentication

The root route reads `api.account.get()` once in `beforeLoad` and puts it in
router context as `me`; the `/(app)` layout gates on it. Argo authenticates the
caller, provisions the application user, and evaluates the dashboard flag with
that user's UUID. During SSR, the transport forwards the
token already refreshed by WorkOS middleware. Browser navigation uses the
same-origin session cookie. The SDK hydrates the same query cache for hooks.

An unauthenticated request redirects to `/api/v1/auth/sign_in` before protected
route components render.

Completed sign-ins return to `/dashboard` inside the pathless `/(app)` group.
The layout checks `customer-dashboard`: disabled redirects home; enabled renders
the dashboard. Existing signed-in navigation keeps its
requested page. Sign-in URLs do not choose a destination based on the flag.

PostHog controls enablement. SSR and browser navigation use the
same Argo evaluation, with the manifest's `false` fallback on failure.

WorkOS user webhooks go to Argo, not Web; see [vendors](../../docs/DEPLOYMENTS.md#vendors).

## Data

Argo's OpenAPI document is the wire contract; `@ftll/client` exports its
generated resource types, such as `Billing` and `Access`, and `Tier`. Import them
from there. Route loaders await entries from
`@ftll/client`'s `api` through the router's `queryClient`, and components read
the same entries with `useSuspenseQuery` and `useMutation`, not raw clients or
hand-built queries.

## Billing

Plan prices come from `api.products.list()`, which reads Polar on every
request; `src/lib/plans.ts` holds each tier's name, copy, and support level. Billing
mutations return hosted checkout and portal URLs. Checkout returns to
`/checkout?tier=<tier>`, which waits until billing owns the tier before moving
to the dashboard; the return parameter never grants access. The dashboard reads
purchases and repository access from Polar and sends the customer to the
portal to connect GitHub. See [billing](../../docs/BILLING.md) for payment,
product, and refund procedures.
