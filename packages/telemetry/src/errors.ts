import { context, propagation, trace } from "@opentelemetry/api"
import { logs, SeverityNumber } from "@opentelemetry/api-logs"

/*
 * Every error is both a Sentry issue and an OpenTelemetry log record, and
 * each leads to the other. Sentry records no traces of its own, so the issue
 * takes the trace and span the error happened in as its trace context,
 * files under the trace id the OTLP backend keeps, and links to that trace.
 * The span records the issue's `sentry.event_id`, and the log record carries
 * it too, so a trace in the backend leads back to the issue. Shared by the
 * server's and the browser's Sentry, and the native app's.
 */

/** The parts of a Sentry event the link reads and writes. */
interface Reported {
  event_id?: string
  exception?: {
    values?: {
      type?: string
      value?: string
      stacktrace?: {
        frames?: {
          function?: string
          filename?: string
          lineno?: number
          colno?: number
        }[]
      }
    }[]
  }
  user?: { id?: string | number }
  tags?: Record<string, unknown>
  contexts?: Record<string, unknown>
}

/** The error as an OpenTelemetry `exception` log record, in its trace. */
const record = (event: Reported) => {
  const exception = event.exception?.values?.at(-1)

  // Sentry lists frames outermost first; a stack trace reads innermost first.
  const lines: string[] = []
  for (const frame of exception?.stacktrace?.frames ?? []) {
    lines.unshift(
      `at ${frame.function ?? "<anonymous>"} (${frame.filename ?? "?"}:${frame.lineno ?? 0}:${frame.colno ?? 0})`,
    )
  }

  logs.getLogger("errors").emit({
    attributes: {
      "exception.message": exception?.value,
      "exception.stacktrace": lines.join("\n"),
      "exception.type": exception?.type,
      "sentry.event_id": event.event_id,
    },
    context: context.active(),
    eventName: "exception",
    severityNumber: SeverityNumber.ERROR,
    severityText: "ERROR",
  })
}

/**
 * Link a Sentry event and the trace it happened in, both ways, and record
 * the error as a log record. `view` is the trace viewer's URL for a trace,
 * with `{trace_id}` where the id goes.
 *
 * @remarks
 * The visitor comes from the request's baggage on the server; the browser
 * sets its Sentry user itself.
 */
export const link = <E extends Reported>(event: E, view?: string): E => {
  const span = trace.getActiveSpan()
  const active = span?.spanContext()
  const traced = active && trace.isSpanContextValid(active) ? active : undefined
  const baggage = propagation.getActiveBaggage()
  const pseudo = baggage?.getEntry("enduser.pseudo.id")?.value
  const session = baggage?.getEntry("session.id")?.value

  if (traced && event.event_id) {
    span?.setAttribute("sentry.event_id", event.event_id)
  }
  record(event)

  return {
    ...event,
    contexts: traced
      ? {
          ...event.contexts,
          trace: { span_id: traced.spanId, trace_id: traced.traceId },
          ...(view && {
            trace_view: { url: view.replace("{trace_id}", traced.traceId) },
          }),
        }
      : event.contexts,
    tags: session ? { ...event.tags, "session.id": session } : event.tags,
    user:
      event.user?.id || !pseudo ? event.user : { ...event.user, id: pseudo },
  }
}
