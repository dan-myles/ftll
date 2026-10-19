import type { QueryClient } from "@tanstack/react-query"

import {
  Outlet,
  createRootRouteWithContext,
  redirect,
} from "@tanstack/react-router"

import { query } from "#desktop/renderer/lib/bridge.ts"

export const Route = createRootRouteWithContext<{
  queryClient: QueryClient
}>()({
  beforeLoad: async ({ context: { queryClient }, location }) => {
    const account = await queryClient.query({
      ...query("account.get"),
      staleTime: "static",
    })
    if (!account && location.pathname !== "/connect") {
      throw redirect({ to: "/connect" })
    }
  },
  loader: async ({ context: { queryClient } }) => {
    await Promise.all([
      queryClient.query({ ...query("app.info"), staleTime: "static" }),
      queryClient.query({ ...query("sync.status"), staleTime: "static" }),
    ])
  },
  component: Shell,
})

/**
 * The window's frame: the grid starts 6px down so the bottom two rows, the
 * statusline and the command line, land exactly on it. The two empty rows
 * at the top are the window's drag handle.
 */
function Shell() {
  return (
    <div className="relative flex h-dvh flex-col overflow-hidden pt-[6px]">
      <div className="absolute inset-x-0 top-0 h-[50px] [-webkit-app-region:drag]" />
      <Outlet />
    </div>
  )
}
