import type { Attributes, Span, TextMapSetter } from "@opentelemetry/api"

import {
  context,
  propagation,
  SpanKind,
  SpanStatusCode,
  trace,
} from "@opentelemetry/api"
import { logs } from "@opentelemetry/api-logs"
import { W3CTraceContextPropagator } from "@opentelemetry/core"
import { OTLPLogExporter } from "@opentelemetry/exporter-logs-otlp-proto"
import { OTLPTraceExporter } from "@opentelemetry/exporter-trace-otlp-proto"
import { resourceFromAttributes } from "@opentelemetry/resources"
import {
  BatchLogRecordProcessor,
  LoggerProvider,
} from "@opentelemetry/sdk-logs"
import {
  BasicTracerProvider,
  BatchSpanProcessor,
} from "@opentelemetry/sdk-trace-base"
import { AppState, Platform } from "react-native"

import { ENV } from "#native/env.generated.ts"
import { baggage } from "#native/lib/visitor.ts"
import { Interactions } from "@ftll/telemetry/interactions"

/*
 * Traces and logs from the app, rooted in what the person did, as the
 * browser's are (see `@ftll/telemetry/interactions`).
 *
 * Launching the app, each press of an action, and each navigation starts an
 * interaction; every API request made while it lasts is its child and sends
 * `traceparent` and the visit's `baggage` on to Argo, so one trace runs from a
 * press through every service it reached. Both signals go to Argo's relay on
 * the stage's origin, which files them as `native`, under its stage and the
 * visitor the batch's own `baggage` names. Batches leave every few seconds,
 * and at once when the app goes to the background, since a suspended app may
 * never run again. Presses record the action's name, never what was typed.
 */

const SIGNALS = `${ENV.APP_ORIGIN}/api/v1/signals`

/** The visit, on every batch, so the relay files it under the visitor. */
const headers = () => Promise.resolve({ baggage: baggage() })

const resource = resourceFromAttributes({
  "os.name": Platform.OS,
  "os.version": String(Platform.Version),
  "service.name": "native",
  "service.version": ENV.APP_RELEASE,
})

const tracing = new BasicTracerProvider({
  resource,
  spanProcessors: [
    new BatchSpanProcessor(
      new OTLPTraceExporter({ headers, url: `${SIGNALS}/spans` }),
    ),
  ],
})
const logging = new LoggerProvider({
  processors: [
    new BatchLogRecordProcessor({
      exporter: new OTLPLogExporter({ headers, url: `${SIGNALS}/records` }),
    }),
  ],
  resource,
})

const tracer = tracing.getTracer("native")
const interactions = new Interactions(tracer)

trace.setGlobalTracerProvider(tracing)
logs.setGlobalLoggerProvider(logging)
context.setGlobalContextManager(interactions)
propagation.setGlobalPropagator(new W3CTraceContextPropagator())

// The launch lasts until the requests it starts, such as restoring the
// session and reading the account, have finished.
interactions.begin(
  "load",
  "app.launch",
  {},
  { startTime: performance.timeOrigin },
)

AppState.addEventListener("change", (state) => {
  if (state !== "background") {
    return
  }
  interactions.hide()
  void tracing.forceFlush()
  void logging.forceFlush()
})

const headerSetter: TextMapSetter<Headers> = {
  set: (carrier, key, value) => {
    carrier.set(key, value)
  },
}

/**
 * `fetch` for the API: each request is a client span in the current
 * interaction, sending `traceparent` and the visit's `baggage`. `@ftll/client`
 * sends every request through it; nothing else calls Argo.
 */
export const traced: typeof fetch = async (input, init) => {
  const request = new Request(input, init)
  const url = new URL(request.url)
  const span: Span = tracer.startSpan(request.method, {
    attributes: {
      "http.request.method": request.method,
      "server.address": url.hostname,
      "url.full": `${url.origin}${url.pathname}`,
    },
    kind: SpanKind.CLIENT,
  })
  interactions.started(span)
  propagation.inject(
    trace.setSpan(context.active(), span),
    request.headers,
    headerSetter,
  )
  request.headers.set("baggage", baggage())

  try {
    const response = await fetch(request)
    span.setAttribute("http.response.status_code", response.status)
    if (response.status >= 500) {
      span.setAttribute("error.type", String(response.status))
      span.setStatus({ code: SpanStatusCode.ERROR })
    }
    return response
  } catch (error) {
    span.setAttribute(
      "error.type",
      error instanceof Error ? error.name : "unknown",
    )
    span.setStatus({ code: SpanStatusCode.ERROR })
    throw error
  } finally {
    span.end()
    interactions.finished(interactions.owner(span))
  }
}

/**
 * Run what a press of `action` does as its own interaction, so the requests
 * it makes, and a navigation it causes, share one trace named after it.
 */
export function press<T>(action: string, run: () => T): T {
  const attributes: Attributes = { "app.action": action }
  interactions.begin("click", `press ${action}`, attributes)
  return run()
}

let route: string | undefined

/** A screen came into focus; every change after the first is a navigation. */
export function navigated(name: string) {
  if (route !== undefined && route !== name) {
    interactions.begin("navigation", `navigation ${name}`, {
      "app.route": name,
    })
  }
  route = name
}
