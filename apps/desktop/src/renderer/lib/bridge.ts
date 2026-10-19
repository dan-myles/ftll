import type { Args, Bridge, Channel } from "#desktop/shared/ipc.ts"

import { queryOptions } from "@tanstack/react-query"

declare global {
  interface Window {
    ftll: Bridge
  }
}

/** The main process's channels, as the preload script exposes them. */
export const bridge = window.ftll

/**
 * A TanStack Query entry for one channel, keyed by the channel and its input.
 *
 * @remarks
 * Loaders prefetch it and components read it with `useSuspenseQuery`, so a
 * screen renders from the cache instead of waiting on main.
 */
export function query<C extends Channel>(channel: C, ...input: Args<C>) {
  return queryOptions({
    queryKey: [channel, ...input],
    queryFn: () => bridge.invoke(channel, ...input),
  })
}
