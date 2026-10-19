import type { ReactNode } from "react"

import {
  focusManager,
  hashKey,
  QueryClientProvider,
} from "@tanstack/react-query"
import { useState } from "react"
import { AppState } from "react-native"

import { ENV } from "#native/env.generated.ts"
import { identify } from "#native/lib/sentry.ts"
import { token } from "#native/lib/session.ts"
import { traced } from "#native/lib/telemetry.ts"
import { api, configure, createApi } from "@ftll/client"

/*
 * Every request goes to the stage's origin with the device's WorkOS access
 * token, which `token` refreshes when it is about to expire, and is traced.
 * React Native has no window focus, so a query refetches when the app returns
 * to the foreground instead.
 */
configure({ baseUrl: ENV.APP_ORIGIN, fetch: traced, getAccessToken: token })

focusManager.setEventListener((focus) => {
  const subscription = AppState.addEventListener("change", (state) => {
    focus(state === "active")
  })
  return () => subscription.remove()
})

const account = hashKey(api.account.get().queryKey)

/** A query cache whose account, once read, names the customer to Sentry. */
function start() {
  const created = createApi()
  identify()
  created.queryClient.getQueryCache().subscribe((event) => {
    if (event.type === "updated" && event.query.queryHash === account) {
      const data = event.query.state.data as { id: string } | null | undefined
      identify(data?.id)
    }
  })
  return created
}

/**
 * One query cache for the signed-in user.
 *
 * @remarks
 * The root layout keys this by user, so signing out or in as someone else
 * starts an empty cache instead of showing the last user's data, and Sentry
 * names the install until the new account is read.
 */
export function ApiProvider({ children }: { children: ReactNode }) {
  // oxlint-disable-next-line react/hook-use-state -- The cache lives as long as this provider and is never replaced.
  const [{ queryClient }] = useState(start)
  return (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  )
}
