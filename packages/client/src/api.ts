import type { CreateCheckoutSession } from "#client/generated/types.gen.ts"

import { mutationOptions, queryOptions } from "@tanstack/react-query"

import { isFailure } from "#client/errors.ts"
import {
  accountGet,
  billingGet,
  billingPortalSessionsCreate,
  checkoutSessionsCreate,
  productsList,
} from "#client/generated/sdk.gen.ts"

/*
 * The FTLL API as TanStack Query options, one entry per endpoint.
 *
 * The tree mirrors Argo's operations, and the comment above each entry is the
 * route it calls. hey-api generates the request functions from Argo's OpenAPI
 * document; these factories are not generated, so query keys and invalidation
 * stay ours. Pass an entry to `useSuspenseQuery`, `useMutation`, or the
 * `QueryClient`; nothing here is a hook.
 *
 * A key is the route's path segments. `meta.invalidates` lists the keys a
 * successful request makes stale; the cache applies it before consumer
 * callbacks run. A test checks that every invalidated key matches a query in
 * this table. Nothing here needs it today: checkout and the portal leave the
 * app for Polar, and billing is re-read when the customer comes back.
 */
export const api = {
  account: {
    // GET /account
    /** `null` when nobody is signed in: signed-out is an answer, not an error. */
    get: () =>
      queryOptions({
        queryKey: ["account"],
        queryFn: async ({ signal }) => {
          try {
            const { data } = await accountGet({ signal })
            return data
          } catch (error) {
            if (isFailure(error, "unauthenticated")) {
              return null
            }
            throw error
          }
        },
      }),
  },

  products: {
    // GET /products
    /** Each plan's current price from Polar; public. */
    list: () =>
      queryOptions({
        queryKey: ["products"],
        queryFn: async ({ signal }) => {
          const { data } = await productsList({ signal })
          return data
        },
      }),
  },

  billing: {
    // GET /billing
    /** Polls while a purchase waits on the customer connecting GitHub in the portal. */
    get: () =>
      queryOptions({
        queryKey: ["billing"],
        queryFn: async ({ signal }) => {
          const { data } = await billingGet({ signal })
          return data
        },
        refetchInterval: (query) =>
          query.state.data?.access?.repository === null ? 15_000 : false,
      }),
  },

  checkout: {
    sessions: {
      // POST /checkout/sessions
      /** Open the returned URL to confirm payment. Success here does not mean paid. */
      create: () =>
        mutationOptions({
          mutationKey: ["checkout", "sessions", "create"],
          mutationFn: async (body: CreateCheckoutSession) => {
            const { data } = await checkoutSessionsCreate({ body })
            return data
          },
        }),
    },
  },

  billingPortal: {
    sessions: {
      // POST /billing_portal/sessions
      /** Open the returned URL for receipts, payment details, and the GitHub connection. */
      create: () =>
        mutationOptions({
          mutationKey: ["billing_portal", "sessions", "create"],
          mutationFn: async () => {
            const { data } = await billingPortalSessionsCreate()
            return data
          },
        }),
    },
  },
}
