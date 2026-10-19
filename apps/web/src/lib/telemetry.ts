import type { Span, TextMapGetter } from "@opentelemetry/api"
import type { AnyRouter } from "@tanstack/react-router"
import type { HandlerCallback } from "@tanstack/react-start/server"

import {
  context,
  defaultTextMapSetter,
  propagation,
  ROOT_CONTEXT,
  SpanKind,
  SpanStatusCode,
  trace,
} from "@opentelemetry/api"
import { logs } from "@opentelemetry/api-logs"
import { AsyncLocalStorageContextManager } from "@opentelemetry/context-async-hooks"
import {
  CompositePropagator,
  W3CBaggagePropagator,
  W3CTraceContextPropagator,
} from "@opentelemetry/core"
import { OTLPLogExporter } from "@opentelemetry/exporter-logs-otlp-proto"
import { OTLPTraceExporter } from "@opentelemetry/exporter-trace-otlp-proto"
import { UndiciInstrumentation } from "@opentelemetry/instrumentation-undici"
import { awsLambdaDetector } from "@opentelemetry/resource-detector-aws"
import {
  detectResources,
  envDetector,
  resourceFromAttributes,
} from "@opentelemetry/resources"
import {
  BatchLogRecordProcessor,
  LoggerProvider,
} from "@opentelemetry/sdk-logs"
import {
  BasicTracerProvider,
  BatchSpanProcessor,
} from "@opentelemetry/sdk-trace-base"
import { env } from "node:process"

import { visit } from "#web/lib/visitor.ts"

/*
 * Traces and logs of server-rendered pages over OTLP, to any OpenTelemetry
 * backend.
 *
 * Only the standard `OTEL_*` variables choose where they go; the SDK reads
 * them itself. Every document request gets one server span named after its
 * route, ending when the response is ready, so its duration is the time to
 * first byte. It carries the visitor (see `visitor.ts`), and the customer
 * once the page knows them. A render span covers the render that precedes
 * it, and every outgoing `fetch`, Argo's API and WorkOS's session refresh
 * alike, adds a client span, so a trace shows the page's waterfall.
 *
 * Only calls to the application's own origin carry `traceparent`, and the
 * visitor in `baggage`, so Argo continues the page's trace and visit and
 * third parties such as WorkOS never see either. The page itself carries the
 * server span's `traceparent`, so the browser's page load joins the trace.
 * Nothing records query strings, headers, cookies, or email addresses.
 *
 * Lambda freezes the sandbox once the response stream ends. The export
 * starts as soon as the server span ends and runs while the page streams,
 * and the stream only closes after it, bounded by one second, so nothing
 * is lost and a page is only delayed when exporting outlasts streaming.
 */

const incoming = new W3CTraceContextPropagator()
const outgoing = new CompositePropagator({
  propagators: [new W3CTraceContextPropagator(), new W3CBaggagePropagator()],
})
const tracer = trace.getTracer("web")
let cold = true

const headers: TextMapGetter<Headers> = {
  keys: (carrier) => [...carrier.keys()],
  get: (carrier, key) => carrier.get(key) ?? undefined,
}

/**
 * Export each signal that has an OTLP endpoint, and return what sends every
 * finished span and log record.
 */
export function install(): () => Promise<void> {
  const resource = resourceFromAttributes({ "service.name": "web" }).merge(
    detectResources({ detectors: [awsLambdaDetector, envDetector] }),
  )

  const traces =
    (env.OTEL_EXPORTER_OTLP_TRACES_ENDPOINT ?? env.OTEL_EXPORTER_OTLP_ENDPOINT)
      ? new BasicTracerProvider({
          resource,
          spanProcessors: [
            new BatchSpanProcessor(
              new OTLPTraceExporter({ timeoutMillis: 1000 }),
            ),
          ],
        })
      : undefined
  const records =
    (env.OTEL_EXPORTER_OTLP_LOGS_ENDPOINT ?? env.OTEL_EXPORTER_OTLP_ENDPOINT)
      ? new LoggerProvider({
          resource,
          processors: [
            new BatchLogRecordProcessor({
              exporter: new OTLPLogExporter({ timeoutMillis: 1000 }),
            }),
          ],
        })
      : undefined
  // The context follows each request through `await`, so its visitor and
  // span reach every fetch and error, exported or not.
  context.setGlobalContextManager(
    new AsyncLocalStorageContextManager().enable(),
  )
  if (records) {
    logs.setGlobalLoggerProvider(records)
  }
  if (!traces) {
    return async () => {
      await records?.forceFlush()
    }
  }
  trace.setGlobalTracerProvider(traces)

  // Undici carries every `fetch` in Node; its instrumentation injects no
  // headers itself, because no global propagator is registered.
  const own = new URL(env.APP_ORIGIN).origin
  new UndiciInstrumentation({
    startSpanHook: (request) => {
      const { origin, pathname } = new URL(request.path, request.origin)
      return { "url.full": `${origin}${pathname}`, "url.query": undefined }
    },
    requestHook: (span, request) => {
      if (request.origin !== own) {
        return
      }
      const carrier: Record<string, string> = {}
      outgoing.inject(
        trace.setSpan(context.active(), span),
        carrier,
        defaultTextMapSetter,
      )
      for (const [key, value] of Object.entries(carrier)) {
        request.addHeader(key, value)
      }
    },
  }).enable()

  return async () => {
    await Promise.all([traces.forceFlush(), records?.forceFlush()])
  }
}

/**
 * Serve a document request inside its server span, continuing the caller's
 * `traceparent`, and keep the browser's visitor cookies.
 *
 * @remarks
 * The span ends when `handle` answers. `flush` starts then, and the body
 * closes only after it settles. Pages are never cached: each carries its own
 * trace and visitor.
 */
export async function serve(
  request: Request,
  handle: (request: Request) => Promise<Response> | Response,
  flush: () => Promise<unknown>,
): Promise<Response> {
  const url = new URL(request.url)
  const visitor = visit(request)
  const parent = incoming.extract(ROOT_CONTEXT, request.headers, headers)
  const span = tracer.startSpan(
    request.method,
    {
      kind: SpanKind.SERVER,
      attributes: {
        "http.request.method": request.method,
        "url.path": url.pathname,
        "user_agent.original": request.headers.get("user-agent") ?? undefined,
        "enduser.pseudo.id": visitor?.anonymous,
        "session.id": visitor?.session,
        "session.previous_id": visitor?.previous,
        "faas.coldstart": cold,
      },
    },
    parent,
  )
  cold = false

  // The visitor rides along as baggage, for Argo and for the page's own
  // telemetry.
  const traced = trace.setSpan(parent, span)
  const scope = visitor
    ? propagation.setBaggage(
        traced,
        propagation.createBaggage({
          "enduser.pseudo.id": { value: visitor.anonymous },
          "session.id": { value: visitor.session },
        }),
      )
    : traced

  const response = await Promise.resolve(
    context.with(scope, () => handle(request)),
  ).catch(async (error: unknown) => {
    span.recordException(error instanceof Error ? error : String(error))
    span.setStatus({ code: SpanStatusCode.ERROR })
    span.end()
    await flush()
    throw error
  })
  record(span, response.status)
  span.end()

  const answer = new Headers(response.headers)
  for (const cookie of visitor?.cookies ?? []) {
    answer.append("set-cookie", cookie)
  }
  if (answer.get("content-type")?.startsWith("text/html")) {
    answer.set("cache-control", "private, no-store")
  }

  // Export while the page streams; the stream closes once it has.
  const sent = flush()
  const init = {
    status: response.status,
    statusText: response.statusText,
    headers: answer,
  }
  if (!response.body) {
    await sent
    return new Response(null, init)
  }
  const body = response.body.pipeThrough(
    new TransformStream({
      flush: async () => {
        await sent
      },
    }),
  )
  return new Response(body, init)
}

/** Record the status on the server span; a 5xx fails it. */
function record(span: Span, status: number) {
  span.setAttribute("http.response.status_code", status)
  if (status >= 500) {
    span.setStatus({ code: SpanStatusCode.ERROR })
    span.setAttribute("error.type", String(status))
  }
}

/**
 * Name the server span after the route the page matched, such as
 * `GET /dashboard/`, record the signed-in customer, and trace the render in
 * its own span.
 */
export function render(
  handler: HandlerCallback<AnyRouter>,
): HandlerCallback<AnyRouter> {
  return (ctx) => {
    // A page no route matched keeps the method as its name, as OpenTelemetry's
    // conventions ask.
    const { matches } = ctx.router.state
    const found = !matches.some(
      (match) => match._notFound || match.status === "notFound",
    )
    const server = trace.getActiveSpan()
    const route = matches.at(-1)?.fullPath
    if (server && route && found) {
      server.setAttribute("http.route", route)
      server.updateName(`${ctx.request.method} ${route}`)
    }

    // The root route resolves the customer as `me`, or null when signed out.
    const { me } = (matches[0]?.context ?? {}) as {
      me?: { id: string } | null
    }
    if (server && me) {
      server.setAttribute("enduser.id", me.id)
    }

    return tracer.startActiveSpan("ssr.render", async (span) => {
      try {
        return await handler(ctx)
      } finally {
        span.end()
      }
    })
  }
}
