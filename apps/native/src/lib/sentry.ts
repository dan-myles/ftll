import * as Sentry from "@sentry/react-native"

import { ENV } from "#native/env.generated.ts"
import { anonymous } from "#native/lib/visitor.ts"
import { link } from "@ftll/telemetry/errors"

/*
 * Sentry in the app, for errors only: OpenTelemetry records the traces (see
 * `telemetry.ts`), and each issue links to the one it happened in. Unlike the
 * browser's, the app reports straight to Sentry: no ad blocker sits in an
 * app, and the native SDK sends crashes itself, which a relay could not
 * carry. Tracing stays off, so Sentry adds no headers to any request. Without
 * a DSN nothing is reported.
 */
Sentry.init({
  beforeSend: (event) => link(event, ENV.TRACE_VIEW_URL),
  dsn: ENV.SENTRY_DSN,
  enableAppStartTracking: false,
  enableAutoPerformanceTracing: false,
  enableNativeFramesTracking: false,
  enableStallTracking: false,
  enableUserInteractionTracing: false,
  environment: ENV.SENTRY_ENVIRONMENT,
  // Report what the error is, never who the person is or what they sent.
  sendDefaultPii: false,
  tracePropagationTargets: [],
})
Sentry.setUser({ id: anonymous })

/** Name the customer on every issue once they sign in, the install before. */
export function identify(id?: string) {
  Sentry.setUser({ id: id ?? anonymous })
}

const reported = new WeakSet<Error>()

/**
 * Report an error a route's error boundary caught, once however often the
 * boundary renders it; uncaught errors reach Sentry on their own.
 */
export function report(error: Error) {
  if (reported.has(error)) {
    return
  }
  reported.add(error)
  Sentry.captureException(error)
}
