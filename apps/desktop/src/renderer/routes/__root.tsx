import type { QueryClient } from "@tanstack/react-query"

import { Outlet, createRootRouteWithContext } from "@tanstack/react-router"

import { Sidebar } from "#desktop/renderer/components/sidebar.tsx"
import { query } from "#desktop/renderer/lib/bridge.ts"
import { Toaster } from "@ftll/ui/components/sonner"
import { ThemeProvider } from "@ftll/ui/components/theme-provider"

export const Route = createRootRouteWithContext<{
  queryClient: QueryClient
}>()({
  loader: async ({ context: { queryClient } }) => {
    await queryClient.query({ ...query("app.info"), staleTime: "static" })
  },
  component: Shell,
})

/** The window's frame: the sidebar beside whichever screen is open. */
function Shell() {
  return (
    <ThemeProvider>
      <div className="flex h-screen overflow-hidden">
        <Sidebar />
        <Outlet />
      </div>
      <Toaster />
    </ThemeProvider>
  )
}
