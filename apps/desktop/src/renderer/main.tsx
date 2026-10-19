import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import {
  RouterProvider,
  createHashHistory,
  createRouter,
} from "@tanstack/react-router"
import { StrictMode } from "react"
import { createRoot } from "react-dom/client"

import { ErrorScreen } from "#desktop/renderer/components/error-screen.tsx"
import { Pending } from "#desktop/renderer/components/pending.tsx"
import { bridge, query } from "#desktop/renderer/lib/bridge.ts"
import { apply } from "#desktop/renderer/lib/theme.ts"
import { routeTree } from "#desktop/renderer/routeTree.gen.ts"

import "@fontsource/commit-mono/400.css"
import "@fontsource/commit-mono/400-italic.css"
import "@fontsource/commit-mono/500.css"
import "@fontsource/commit-mono/600.css"
import "#desktop/renderer/styles/globals.css"

/*
 * A built app loads its renderer from a file, which has no server to answer
 * deep paths, so the router keeps its location in the hash.
 */
const queryClient = new QueryClient()

const router = createRouter({
  routeTree,
  history: createHashHistory(),
  context: { queryClient },
  defaultPreload: "intent",
  defaultPreloadStaleTime: 0,
  defaultPendingComponent: Pending,
  defaultErrorComponent: ErrorScreen,
  Wrap: ({ children }) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  ),
})

/*
 * Main reports what changed, and refetching it keeps every screen current
 * without the renderer polling: sync status, the inbox and open threads, or
 * the whole app when the account switches.
 */
bridge.subscribe((topic) => {
  // Queries only: a mutation in flight, such as signing in, still finishes.
  if (topic === "account") {
    queryClient.removeQueries()
    void router.invalidate()
    return
  }
  if (topic === "sync") {
    void queryClient.invalidateQueries({
      queryKey: query("sync.status").queryKey,
    })
    return
  }
  void queryClient.invalidateQueries({ queryKey: ["threads.list"] })
  void queryClient.invalidateQueries({ queryKey: ["threads.get"] })
})

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router
  }
}

// The chosen colour scheme, and how many times the app has opened: the
// command line offers `? keys` for the first five.
apply()
localStorage.setItem(
  "launches",
  String(Number(localStorage.getItem("launches") ?? 0) + 1),
)

const root = document.querySelector("#root")
if (!root) {
  throw new Error("The renderer's index.html has no #root element.")
}

createRoot(root).render(
  <StrictMode>
    <RouterProvider router={router} />
  </StrictMode>,
)
