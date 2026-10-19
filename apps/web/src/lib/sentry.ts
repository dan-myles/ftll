import * as Sentry from "@sentry/tanstackstart-react"
import { createIsomorphicFn } from "@tanstack/react-start"

import { read } from "#web/lib/page.ts"
import { link } from "@ftll/telemetry/errors"

/*
 * Sentry in the browser, for errors only: OpenTelemetry records the traces
 * (see `browser.ts`), and each issue links to the one it happened in. Ad
 * blockers drop requests to Sentry, so envelopes go through Argo's relay on
 * the page's own origin. Without a DSN nothing is reported.
 */

/** Start Sentry in the browser. The server starts its own in `server.ts`. */
export const startSentry = createIsomorphicFn().client(() => {
  const view = read("trace-view-url")

  Sentry.init({
    dsn: read("sentry-dsn"),
    environment: read("sentry-environment"),
    release: read("release"),
    tunnel: "/api/v1/signals/envelope",
    // Report what the error is, never what the visitor sent or stores.
    dataCollection: {
      userInfo: false,
      cookies: false,
      httpHeaders: false,
      httpBodies: [],
      urlQueryParams: false,
    },
    beforeSend: (event) => link(event, view),
  })
  Sentry.setUser({ id: read("enduser-pseudo-id") })
})

/** Name the customer on every issue once they sign in, the browser before. */
export const identify = createIsomorphicFn().client(
  (id: string | undefined) => {
    Sentry.setUser({ id: id ?? read("enduser-pseudo-id") })
  },
)
