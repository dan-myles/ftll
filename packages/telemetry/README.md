# Telemetry

What every client and server shares to follow [telemetry](../../docs/TELEMETRY.md),
imported from `@ftll/telemetry/errors`.

- `link(event, view)` is a Sentry `beforeSend`: it files the issue under the
  OpenTelemetry trace and span it happened in, links that trace in the trace
  viewer `view` (a URL with `{trace_id}` where the id goes), records the
  issue's id on the span, and emits the error as an `exception` log record.
  Web's server and browser and the native app all report through it.
