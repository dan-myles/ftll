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
import { routeTree } from "#desktop/renderer/routeTree.gen.ts"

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

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router
  }
}

const root = document.querySelector("#root")
if (!root) {
  throw new Error("The renderer's index.html has no #root element.")
}

createRoot(root).render(
  <StrictMode>
    <RouterProvider router={router} />
  </StrictMode>,
)
