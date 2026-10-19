import * as Sentry from "@sentry/tanstackstart-react"
import {
  createStartHandler,
  defaultStreamHandler,
} from "@tanstack/react-start/server"
import { configure } from "@workos/authkit-session"
import { env } from "node:process"

import { install, render, serve } from "#web/lib/telemetry.ts"
import { link } from "@ftll/telemetry/errors"

/* The frontend stack injects the server's configuration, typed by the
 * schema's generated `env.generated.d.ts`. The build bundles this entry
 * without executing it; no values are embedded in artifacts. */
configure({
  apiKey: env.WORKOS_WEB_API_KEY,
  clientId: env.WORKOS_WEB_CLIENT_ID,
  cookieName: env.WORKOS_COOKIE_NAME,
  cookiePassword: env.WORKOS_COOKIE_PASSWORD,
  redirectUri: env.WORKOS_REDIRECT_URI,
})

/* OpenTelemetry owns tracing and trace propagation, so Sentry only reports
 * errors: its outgoing-request hooks would add headers of their own to every
 * `fetch`. Its OpenTelemetry integration files each issue under the active
 * trace, and `link` adds the trace's link, the visitor, and the error's log
 * record. Sentry never sets a user itself, so nothing outlives a request. */
const flush = install()
Sentry.init({
  dsn: env.SENTRY_DSN,
  environment: env.SENTRY_ENVIRONMENT,
  release: env.SENTRY_RELEASE,
  enableOpenTelemetrySetup: false,
  integrations: (defaults) => [
    ...defaults.filter(({ name }) => name !== "Http" && name !== "NodeFetch"),
    Sentry.openTelemetryIntegration(),
  ],
  // Report what the error is, never what the visitor sent or stores.
  dataCollection: {
    userInfo: false,
    cookies: false,
    httpHeaders: false,
    httpBodies: [],
    urlQueryParams: false,
  },
  beforeSend: (event) => link(event, env.TRACE_VIEW_URL),
})

const handle = createStartHandler(render(defaultStreamHandler))

/* Traces and errors leave before Lambda freezes the sandbox. */
export default {
  fetch: (request: Request) =>
    serve(request, handle, () => Promise.all([flush(), Sentry.flush(1000)])),
}
