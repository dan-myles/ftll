import { context, defaultTextMapSetter, propagation } from "@opentelemetry/api"
import { W3CTraceContextPropagator } from "@opentelemetry/core"
import { createIsomorphicFn } from "@tanstack/react-start"
import { env } from "node:process"

/*
 * Builds carry no configuration, so the browser learns what its telemetry
 * needs from the page: the server renders it as meta tags, and the browser
 * reads them back before starting Sentry and OpenTelemetry. `traceparent`
 * is the page's server span, so the browser's page load joins its trace,
 * and `enduser-pseudo-id` names the browser to Sentry before sign-in.
 */
const names = [
  "sentry-dsn",
  "sentry-environment",
  "release",
  "trace-view-url",
  "traceparent",
  "enduser-pseudo-id",
] as const

/**
 * The page's telemetry meta tags: from the environment and the request on
 * the server, and from the rendered page in the browser, so hydration keeps
 * them.
 */
export const pageMeta = createIsomorphicFn()
  .server(() => {
    const carrier: Record<string, string> = {}
    new W3CTraceContextPropagator().inject(
      context.active(),
      carrier,
      defaultTextMapSetter,
    )
    const baggage = propagation.getActiveBaggage()

    const values: Record<(typeof names)[number], string | undefined> = {
      "sentry-dsn": env.SENTRY_DSN,
      "sentry-environment": env.SENTRY_ENVIRONMENT,
      release: env.SENTRY_RELEASE,
      "trace-view-url": env.TRACE_VIEW_URL,
      traceparent: carrier.traceparent,
      "enduser-pseudo-id": baggage?.getEntry("enduser.pseudo.id")?.value,
    }
    return names.map((name) => ({ name, content: values[name] ?? "" }))
  })
  .client(() => names.map((name) => ({ name, content: read(name) ?? "" })))

/** A telemetry meta tag's value in the browser, if the server set one. */
export function read(name: (typeof names)[number]): string | undefined {
  return (
    document.querySelector<HTMLMetaElement>(`meta[name="${name}"]`)?.content ||
    undefined
  )
}
