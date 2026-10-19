import { captureException } from "@sentry/tanstackstart-react"
import { QueryClientProvider } from "@tanstack/react-query"
import { createRouter as createTanStackRouter } from "@tanstack/react-router"
import { setupRouterSsrQueryIntegration } from "@tanstack/react-router-ssr-query"
import { AuthKitProvider } from "@workos/authkit-tanstack-react-start/client"

import { ErrorScreen } from "#web/components/error-screen.tsx"
import { NotFound } from "#web/components/not-found.tsx"
import { Pending } from "#web/components/pending.tsx"
import { apiOptions } from "#web/lib/api.ts"
import { followRouter, startTelemetry } from "#web/lib/browser.ts"
import { identify, startSentry } from "#web/lib/sentry.ts"
import { routeTree } from "#web/routeTree.gen.ts"
import { configure, createApi } from "@ftll/client"

/** One query cache per router, so SSR requests never share data. */
export function getRouter() {
  startTelemetry()
  startSentry()
  configure(apiOptions())
  const api = createApi()
  const router = createTanStackRouter({
    routeTree,
    defaultPreload: "intent",
    scrollRestoration: true,
    defaultPreloadStaleTime: 0,
    defaultErrorComponent: ErrorScreen,
    // Only the browser catches render errors; the server reports its own.
    defaultOnCatch: (error) => captureException(error),
    defaultNotFoundComponent: NotFound,
    defaultPendingComponent: Pending,
    context: { queryClient: api.queryClient },
    InnerWrap: ({ children }) => (
      <AuthKitProvider>
        <QueryClientProvider client={api.queryClient}>
          {children}
        </QueryClientProvider>
      </AuthKitProvider>
    ),
  })

  // Follow each navigation, and name the customer on issues once the root
  // route has resolved them.
  followRouter(router)
  router.subscribe("onResolved", () => {
    identify(router.state.matches[0]?.context.me?.id)
  })

  setupRouterSsrQueryIntegration({
    router,
    queryClient: api.queryClient,
    wrapQueryClient: false,
    dehydrateOptions: {
      shouldDehydrateQuery: (query) => query.state.status === "success",
    },
  })
  router.serverSsrLifecycle = {
    ...router.serverSsrLifecycle,
    onServerSsrAttach: [
      ...(router.serverSsrLifecycle?.onServerSsrAttach ?? []),
      (server) =>
        server.onCleanup(() => {
          api.dispose()
        }),
    ],
  }

  return router
}

declare module "@tanstack/react-router" {
  interface Register {
    router: ReturnType<typeof getRouter>
  }
}
