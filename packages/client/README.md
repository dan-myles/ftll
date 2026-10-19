# API client

`@ftll/client` exports `api`: the FTLL API as TanStack Query options, one
entry per endpoint. It ships no hooks. Components call `useSuspenseQuery`,
`useQuery`, and `useMutation` themselves, loaders pass the same options to the
`QueryClient`, and a native app can import the same table.

```tsx
import { api } from "@ftll/client"

const billing = useSuspenseQuery(api.billing.get())
const checkout = useMutation({ ...api.checkout.sessions.create(), ...redirect })
checkout.mutate({ tier: "pro" })

queryClient.query({ ...api.billing.get(), staleTime: "static" }) // in a loader
queryClient.invalidateQueries({ queryKey: api.billing.get().queryKey })
```

[hey-api](https://heyapi.dev) generates the SDK in `src/generated/` from Argo's
OpenAPI document, `services/argo/openapi.json`, which aide writes from Argo's
routes. It is read by path because Argo is a Cargo crate, and Turborepo
regenerates it first. The SDK holds the wire types,
the failures each operation can answer with, one request function per
operation, and a bundled fetch client with no runtime dependency.
`openapi-ts.config.ts` configures it and leaves out the `auth` and `webhooks`
tags. Run `task generate`; never edit the output by hand. `@hey-api/openapi-ts` is
pinned to an exact version because it is pre-1.0 and its output changes between
releases.

`src/client.ts` configures the generated client once, and the query and
mutation factories in `src/api.ts` stay hand-written, keeping query keys and
invalidation ours.

## The table

`src/api.ts` is the whole API. The tree mirrors the operations, and the comment
above each entry is the route it calls.

| Entry                                 | Route                           | Notes                                                       |
| ------------------------------------- | ------------------------------- | ----------------------------------------------------------- |
| `api.account.get()`                   | `GET /account`                  | `null` when signed out                                      |
| `api.products.list()`                 | `GET /products`                 | Each plan's current price from Polar; public                |
| `api.billing.get()`                   | `GET /billing`                  | Polls every 15 seconds while repository access is pending   |
| `api.checkout.sessions.create()`      | `POST /checkout/sessions`       | Variables `{ tier }`; success is a URL, not a payment       |
| `api.billingPortal.sessions.create()` | `POST /billing_portal/sessions` | A URL for receipts, payment details, and the GitHub account |

### Adding an endpoint

Add it to Argo first and run `task generate`, then add one entry here by copying a
neighbor. It calls the SDK function named by the endpoint's operation id,
passing TanStack's `signal` to reads, and returns its `data`:
`checkoutSessionsCreate({ body })`.

- A key is the route's path segments: `GET /billing` is `["billing"]`. Keys are
  hierarchical, so invalidating a prefix clears everything under it.
- Mutation variables are whatever reads best at the call site; the entry maps them
  onto the request.
- `meta.invalidates` lists the keys a successful request makes stale. The cache
  applies it before consumer callbacks run. `src/api.test.ts` fails when an
  invalidated key matches no query, which is how a mistyped key shows up.
- Override any option by spreading: `{ ...api.billing.get(), refetchInterval: 3000 }`.

## Setup

```ts
configure({ baseUrl, getAccessToken, fetch }) // once, before the first request
const { queryClient, dispose } = createApi() // one per router
```

`configure` tells every request where the API lives and how to find the caller's
token. Browsers rely on session cookies; SSR and native callers supply
`getAccessToken`. The generated client resolves the token where each request
starts, in the caller's own async context, and sends it as a bearer credential
on operations that accept one, so concurrent SSR requests never read each
other's. `fetch` replaces the global one, so the native app can trace each
request itself. Argo never redirects an API call, so a redirect is an error.

`createApi` makes the `QueryClient`, one per router, so SSR requests never share
cached data. Router and hydration wiring belong to the app.

## Errors

A failed query or mutation rejects with an `ApiError` carrying the HTTP status
and, for a contract failure, its `{ error: { code, message } }` body. One error
interceptor on the generated client builds it. Transport problems reject with
the platform's own error.

```tsx
if (isFailure(checkout.error, "plan_already_owned")) {
  toast.error(messageOf(checkout.error))
}
```

- `isFailure(error, code)` checks for one contract failure by its code; the
  code is typed as the `Failure` codes, so a typo fails typecheck. `Failure`
  covers the contract failures only; the document also lists axum's plain-text
  rejections of malformed requests, which carry no code.
- `messageOf(error)` is the declared sentence for a contract failure, or one
  fallback sentence for a transport problem, a rejected request, or a defect.

Requests do not retry by default, and success bodies are not validated at
runtime: the document is generated from the Rust types Argo serializes. The package also exports the
resource types (`Access`, `Account`, `Billing`, `Product`, `Purchase`), the
`Failure` union, and `Tier`, which is both the tier type and an object of every
tier, lowest first (`z.enum(Tier)`). See [billing](../../docs/BILLING.md) for backend
behavior.
