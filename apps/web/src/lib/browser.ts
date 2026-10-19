import type { TextMapGetter } from "@opentelemetry/api"
import type { LogRecord } from "@opentelemetry/api-logs"
import type { AnyRouter } from "@tanstack/react-router"

import { propagation, ROOT_CONTEXT, trace } from "@opentelemetry/api"
import { FetchInstrumentation } from "@opentelemetry/browser-instrumentation/experimental/fetch"
import { NavigationTimingInstrumentation } from "@opentelemetry/browser-instrumentation/experimental/navigation-timing"
import { WebVitalsInstrumentation } from "@opentelemetry/browser-instrumentation/experimental/web-vitals"
import { startLogsSdk } from "@opentelemetry/browser-sdk/logs"
import { startTracesSdk } from "@opentelemetry/browser-sdk/traces"
import { W3CTraceContextPropagator } from "@opentelemetry/core"
import { registerInstrumentations } from "@opentelemetry/instrumentation"
import { createIsomorphicFn } from "@tanstack/react-start"

import { read } from "#web/lib/page.ts"
import { Interactions } from "@ftll/telemetry/interactions"

/*
 * Traces from the browser, rooted in what the visitor did.
 *
 * Each click on something interactive, each route change, and the first
 * page load starts an interaction: a root span that every request made while
 * it lasts joins as a child, carrying `traceparent` on to Argo. So one trace
 * runs from a click through every service it reached. The page load
 * continues the trace of the server render that produced it (see `page.ts`),
 * and a navigation a click caused is that click's child.
 *
 * Browsers lose context across `await`, so requests find their interaction
 * through `Interactions` from `@ftll/telemetry`, which the native app shares.
 * Navigation timings are log records in the page load's
 * trace. Web Vitals are log records outside any interaction: the browser
 * reports Largest Contentful Paint at the first input, which would otherwise
 * file it under a click.
 *
 * Everything goes to Argo's relay on the page's own origin, which files it
 * with the visitor from the page's cookies. Clicks record the element's tag,
 * id, role, and `data-action`, never its text; name an action with
 * `data-action` to give its traces a readable name.
 */

const SIGNALS = "/api/v1/signals"

/** Elements whose clicks start an interaction. */
const INTERACTIVE =
  "[data-action], a, button, input, select, textarea, summary, [role=button], [role=link], [role=tab], [role=menuitem]"

const interactions = new Interactions(trace.getTracer("browser"))

const meta: TextMapGetter<Record<string, string | undefined>> = {
  keys: (carrier) => Object.keys(carrier),
  get: (carrier, key) => carrier[key],
}

/** File a page-wide record, such as a Web Vital, under no interaction. */
function page(record: LogRecord): void {
  record.context = ROOT_CONTEXT
}

/** A short, stable selector for a clicked element; never its text. */
function selector(element: HTMLElement): string {
  const tag = element.tagName.toLowerCase()
  const id = element.id ? `#${element.id}` : ""
  const { action } = element.dataset
  const role = element.getAttribute("role")
  return `${tag}${id}${action ? `[data-action="${action}"]` : ""}${role ? `[role="${role}"]` : ""}`
}

/**
 * Start OpenTelemetry in the browser, before Sentry, so its fetch wrapper
 * sees every request first.
 */
export const startTelemetry = createIsomorphicFn().client(() => {
  const version = read("release")
  const url = (path: string) => `${window.location.origin}${SIGNALS}/${path}`

  // End interactions before the SDK flushes on the same events.
  window.addEventListener("pagehide", () => {
    interactions.hide()
  })
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") {
      interactions.hide()
    }
  })

  startTracesSdk({
    serviceName: "browser",
    serviceVersion: version,
    exportConfig: { url: url("spans") },
    contextManager: interactions,
    propagators: [new W3CTraceContextPropagator()],
  })
  startLogsSdk({
    serviceName: "browser",
    serviceVersion: version,
    exportConfig: { url: url("records") },
  })
  registerInstrumentations({
    instrumentations: [
      new FetchInstrumentation({
        ignoreUrls: [new RegExp(`^${window.location.origin}${SIGNALS}/`, "u")],
        sanitizeUrl: (href) => href.split("?")[0] ?? href,
        requestHook: (span) => {
          interactions.started(span)
        },
        applyCustomAttributesOnSpan: (span) => {
          interactions.finished(interactions.owner(span))
        },
      }),
      new NavigationTimingInstrumentation(),
      new WebVitalsInstrumentation({ applyCustomLogRecordData: page }),
    ],
  })

  // The page load continues the server render's trace and lasts at least
  // until the page has loaded.
  const loaded = document.readyState === "complete"
  interactions.begin(
    "load",
    "page.load",
    { "url.path": window.location.pathname },
    {
      parent: propagation.extract(
        ROOT_CONTEXT,
        { traceparent: read("traceparent") },
        meta,
      ),
      startTime: performance.timeOrigin,
      pending: loaded ? 0 : 1,
    },
  )
  const load = interactions.loading()
  if (!loaded) {
    window.addEventListener(
      "load",
      () => {
        interactions.finished(load)
      },
      { once: true },
    )
  }

  document.addEventListener(
    "click",
    (event) => {
      const target =
        event.target instanceof Element
          ? event.target.closest<HTMLElement>(INTERACTIVE)
          : null
      if (!target) {
        return
      }
      const { action } = target.dataset
      const tag = target.tagName.toLowerCase()
      interactions.begin("click", `click ${action ?? tag}`, {
        "browser.tag_name": tag,
        "browser.css_selector": selector(target),
        "app.action": action,
      })
    },
    { capture: true },
  )
})

/**
 * Trace the router's navigations: each route change is an interaction,
 * named after its route once it resolves.
 */
export const followRouter = createIsomorphicFn().client((router: AnyRouter) => {
  router.subscribe("onBeforeNavigate", (event) => {
    if (!event.fromLocation || !event.pathChanged) {
      return
    }
    interactions.begin("navigation", "navigation", {
      "url.path": event.toLocation.pathname,
    })
  })
  router.subscribe("onResolved", () => {
    const route = router.state.matches.at(-1)?.fullPath
    if (route) {
      interactions.name(`navigation ${route}`)
    }
  })
})
