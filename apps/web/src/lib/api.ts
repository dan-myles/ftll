import { createIsomorphicFn } from "@tanstack/react-start"
import { getAuthKitContext } from "@workos/authkit-tanstack-react-start"
import { env } from "node:process"

/** Where the API lives and who is calling, for `configure` in the router. */
export const apiOptions = createIsomorphicFn()
  .server(() => ({
    baseUrl: env.APP_ORIGIN,
    // Reuse the session already refreshed by the WorkOS request middleware.
    // oxlint-disable-next-line eslint/require-await -- The API client takes an async token source; WorkOS resolves this one synchronously.
    getAccessToken: async () => {
      const auth = getAuthKitContext().auth()
      return auth.user ? auth.accessToken : null
    },
  }))
  .client(() => ({ baseUrl: window.location.origin }))
