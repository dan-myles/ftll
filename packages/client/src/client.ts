import type { QueryKey } from "@tanstack/react-query"

import {
  matchQuery,
  MutationCache,
  QueryCache,
  QueryClient,
} from "@tanstack/react-query"

import { ApiError, isFailureBody } from "#client/errors.ts"
import { client } from "#client/generated/client.gen.ts"

/*
 * The one place requests are configured.
 *
 * hey-api generates one request function per operation over a shared fetch
 * client. What varies per application is set once with `configure`: where
 * the API lives, how to find the caller's access token, and, for a client
 * that traces its own requests, how to send them. The query
 * cache is not shared: `createApi` makes one per router, so SSR requests never
 * see each other's data.
 */

/** Requests that change server state name the cached reads they make stale. */
// oxlint-disable-next-line typescript/consistent-type-definitions -- TanStack meta needs the implicit index signature only a type alias has.
type Meta = { readonly invalidates?: readonly QueryKey[] }

declare module "@tanstack/react-query" {
  interface Register {
    queryMeta: Meta
    mutationMeta: Meta
  }
}

interface Settings {
  /** Absolute origin during SSR and in native apps; omit in a browser to use the page's origin. */
  readonly baseUrl?: string
  /** Resolves the bearer token for the current caller; browsers rely on session cookies instead. */
  readonly getAccessToken?: () => Promise<string | null | undefined>
  /** Sends each request; the native app passes one that traces it. Defaults to the global `fetch`. */
  readonly fetch?: typeof fetch
}

/**
 * Set where the API lives and how to authenticate. Call once, before the first request.
 *
 * @remarks
 * The access token is resolved per request, in the caller's own async context,
 * so a server rendering several requests at once never sends another request's
 * token. The session cookie needs nothing here: a browser sends it itself.
 * Argo never redirects an API call, so a redirect is an error: it would mean a
 * misrouted request. A response other than success rejects with `ApiError`;
 * transport failures keep the platform's own error.
 */
export const configure = ({
  baseUrl = "",
  getAccessToken,
  fetch,
}: Settings) => {
  client.setConfig({
    auth: async ({ scheme }) =>
      scheme === "bearer"
        ? ((await getAccessToken?.()) ?? undefined)
        : undefined,
    baseUrl,
    fetch,
    redirect: "error",
  })
}

client.interceptors.error.use((body, response) =>
  response && !response.ok
    ? new ApiError(response.status, isFailureBody(body) ? body : undefined)
    : body,
)

/** One query cache per router: per request during SSR, once in a browser or native app. */
export function createApi() {
  const queryClient: QueryClient = new QueryClient({
    queryCache: new QueryCache({
      onSuccess: (_data, query) => {
        invalidate(query.meta?.invalidates)
      },
    }),
    mutationCache: new MutationCache({
      onSuccess: (_data, _variables, _context, mutation) =>
        invalidate(mutation.meta?.invalidates),
    }),
    defaultOptions: {
      queries: { staleTime: 30_000, retry: false },
      mutations: { retry: false },
    },
  })

  /** Runs before consumer callbacks, so mutation success handlers observe fresh reads. */
  function invalidate(keys: readonly QueryKey[] = []) {
    if (keys.length === 0) {
      return
    }

    return queryClient.invalidateQueries({
      predicate: (query) =>
        keys.some((queryKey) => matchQuery({ queryKey }, query)),
    })
  }

  return { queryClient, dispose: () => queryClient.clear() }
}
