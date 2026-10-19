# Telemetry

Every signal the system produces is OpenTelemetry, stored in Axiom: traces,
logs, and errors, from the browser, the native app, Web's server, and Argo
alike. Sentry
triages errors on top, linked to the traces they happened in. This page is the
model, the field dictionary, and the rules every service follows. Variables
and delivery are in [the environment contract](./ENVIRONMENT.md#argo-telemetry).

## Where it goes

| Signal               | Store                                                                     | Written by                                                             |
| -------------------- | ------------------------------------------------------------------------- | ---------------------------------------------------------------------- |
| Traces               | Axiom `ftll-<account>-traces` (`otel:traces:v1`)                          | Browser and native app (through Argo's relay), Web's server, Argo      |
| Logs, events, errors | Axiom `ftll-<account>-logs` (`otel:logs:v1`)                              | Browser and native app (through the relay), Web's server, Argo         |
| Error issues         | Sentry `ftll-web`, `ftll-native`, `ftll-argo` (`-<account>` outside prod) | Browser (through the relay), native app (directly), Web's server, Argo |

Each AWS account has its own Axiom organization and one pair of datasets,
shared by all its stages: `ftll-production-*` for `prod`, and
`ftll-development-*` for the Development account's cloud stages, pull
request previews and every developer's local `task dev`. A future Staging
account gets `ftll-staging-*`. Every service writes to the same pair, because Axiom shows a trace
only within one dataset, and `deployment.environment.name` and
`deployment.name` tell stages apart. Removing a stage never deletes the pair.
Each service exports with its own ingest-only token, which its stack mints; no
operator handles one. Only the standard
`OTEL_*` variables choose the backend, so moving off Axiom is configuration.
Traces are kept in full: sample only past about a thousand traces a second,
and then keep every error and slow request.

## One trace, from a click to the database

1. **Browser** (`apps/web/src/lib/browser.ts`). A click on something
   interactive, a route change, or the first page load starts an
   _interaction_: a root span, `click <action>`, `navigation <route>`, or
   `page.load`. Every request made while it lasts is its child and sends
   `traceparent`. A navigation a click caused is that click's child. The page
   load continues the trace of the server render that produced it, from the
   page's `<meta name="traceparent">`. An interaction ends half a second after
   its last request, after ten seconds, when the next one starts, or when the
   page hides. A request outside any interaction, such as a background
   refetch, is a trace of its own.
2. **Relay** (`services/argo/src/modules/signals`). The browser posts OTLP and
   Sentry envelopes to `/api/v1/signals/*` on its own origin, and the native
   app posts OTLP to the same paths on its stage's origin. Argo keeps only
   allow-listed attributes, files the batch as `browser` or `native` by how
   the request came, stamps the visitor from the page's cookies or the app's
   `baggage` and the stage itself, corrects a skewed clock, and forwards with
   its own credentials.
3. **Web's server** (`apps/web/src/lib/telemetry.ts`). A document request's
   server span, `GET <route>`, ends at the first byte. A render span and a
   client span per `fetch` sit under it. Calls to `APP_ORIGIN` carry
   `traceparent` and the visitor in `baggage`.
4. **Argo** (`services/argo/src/services/telemetry`). The server span,
   `METHOD /api/v1/...`, continues the caller's trace. Operations add
   `subject.operation` spans; each SQL statement and outbound call adds a
   client span; the server span sums both.

The native app (`apps/native/src/lib/telemetry.ts`) follows the browser's
model through the same `Interactions` from `@ftll/telemetry`: launching the
app (`app.launch`), a press of an action (`press <action>`), and a navigation
(`navigation <route>`) start interactions, and every API request is a client
span in the current one that sends `traceparent` and the visit's `baggage`.
It sends its batches every few seconds and when it goes to the background.

Third parties never receive `traceparent` or `baggage`. Their callbacks, such
as WorkOS webhooks relayed by Hookdeck, start new traces; link them by `enduser.id`.

## Who: the visitor

Two first-party cookies, issued by whichever of Web and Argo answers a browser
first, name the visitor (`services/argo/src/shared/visitor.rs` is the
contract; `apps/web/src/lib/visitor.ts` mirrors it). The native app keeps the
same ids on the device (`apps/native/src/lib/visitor.ts`), its install's id
lasting until the app is removed, and sends them in `baggage`:

| Cookie         | Lifetime                                       | Attribute           |
| -------------- | ---------------------------------------------- | ------------------- |
| `anonymous_id` | One year                                       | `enduser.pseudo.id` |
| `session_id`   | Thirty minutes without a request, a day in all | `session.id`        |

Both are `HttpOnly; SameSite=Lax`, `Secure` over HTTPS. A visit that expires
starts a new one, recording `session.previous_id`. Sign-in emits an
`identity.linked` log record joining `enduser.pseudo.id` to `enduser.id`, so
activity before sign-in reads as the customer's; the native app signs in
without Argo, so its signed-in requests' server spans carry both ids instead.
WorkOS has no anonymous sessions; these ids are the application's own.

## Errors and Sentry

Sentry records no traces. Every issue carries the trace and span it happened
in as its trace context, so Sentry files it under the trace id Axiom keeps and
`trace:<id>` finds it, and its `trace_view` context links to the trace in
Axiom (`TRACE_VIEW_URL`). The span records the issue's `sentry.event_id`, and
every error is also an `exception` log record carrying it, so a trace leads
back to its issue. Issues name the customer by `enduser.id`, or the browser by
`enduser.pseudo.id`, and tag `session.id`. Sentry collects no IP addresses,
cookies, headers, bodies, or query strings. Browser stack traces in Axiom stay
minified; Sentry symbolicates them from the source maps Web's build uploads.
The native app reports to Sentry directly rather than through the relay: no
ad blocker sits in an app, and its native SDK sends crashes itself. Its
release builds upload their source maps to its project.

## Field dictionary

Resource attributes, on everything a service emits:

| Attribute                     | Meaning                                                                                                         |
| ----------------------------- | --------------------------------------------------------------------------------------------------------------- |
| `service.name`                | `argo`, `web`, `browser`, or `native`                                                                           |
| `service.version`             | The deployed commit, `-dirty` when deployed from local changes                                                  |
| `vcs.ref.head.revision`       | The deployed commit                                                                                             |
| `vcs.repository.url.full`     | The repository, so a commit becomes a link                                                                      |
| `deployment.environment.name` | `production`, `staging`, `preview` (`pr-<n>`), or `development` (local `task dev` and cloud development stages) |
| `deployment.name`             | The stage, such as `prod`, `dev`, `pr-42`, or `dev_<user>`                                                      |
| `faas.*`, `cloud.*`           | The Lambda function and region, where one runs the service                                                      |
| `os.name`, `os.version`       | The native app's platform, `ios` or `android`, and its version                                                  |

Span and log attributes:

| Attribute                                                     | Where                      | Meaning                                                       |
| ------------------------------------------------------------- | -------------------------- | ------------------------------------------------------------- |
| `enduser.id`                                                  | Server spans, issues       | The signed-in customer's application id                       |
| `enduser.pseudo.id`                                           | Everything                 | The browser, across visits and sign-ins                       |
| `session.id`, `session.previous_id`                           | Everything                 | The visit, and the one it replaced                            |
| `http.route`                                                  | Server spans               | The route template; also the span name after the method       |
| `http.response.status_code`, `error.type`                     | Server and client spans    | The answer; a 5xx fails a server span                         |
| `http.response.body.size`                                     | Argo server spans          | Response bytes, when known                                    |
| `app.db.statements`, `app.db.duration_ms`                     | Argo server spans          | SQL statements the request ran, and their total time          |
| `app.http.calls`, `app.http.duration_ms`                      | Argo server spans          | Outbound calls the request made, and their total time         |
| `db.query.summary`, `db.operation.name`, `db.collection.name` | SQL client spans           | The statement's shape, such as `SELECT users`; never its text |
| `faas.coldstart`                                              | Server spans               | The sandbox's first request                                   |
| `code.file.path`, `code.line.number`                          | Argo spans                 | Where the span began                                          |
| `sentry.event_id`                                             | Spans, `exception` records | The Sentry issue an error became                              |
| `app.interaction.type`, `app.interaction.end`                 | Client interactions        | `load`, `click`, or `navigation`; and why it ended            |
| `browser.tag_name`, `browser.css_selector`, `app.action`      | Click interactions         | The element, and its `data-action` name or the app's action   |
| `app.route`                                                   | Native navigations         | The Expo Router route the app moved to                        |

Events are log records named by `event.name`, or by the record's event name
from the browser: `exception`, `identity.linked`, `feature_flag.evaluation`
(`feature_flag.key`, `feature_flag.result.value`,
`feature_flag.result.reason`), `browser.web_vital`, and
`browser.navigation_timing`. Spans carry no events; OpenTelemetry has
deprecated them.

## Deploys and alerts

Each stack's deploy leaves an Axiom `deploy` annotation, titled with the
service and commit and linking to it, on both datasets, so a chart shows which
change a regression followed. Production declares two monitors on the traces
dataset, grouped by service: failing server spans, and server spans slower
than a second. Polylane adds its notifier to every monitor; set
`AXIOM_POLYLANE_NOTIFIER_ID` so a deploy keeps it.

## Rules for every service

- Continue incoming `traceparent`, and export to the stage's datasets through
  the `OTEL_*` variables your stack binds, with your own `service.name`.
- Send `traceparent` and `baggage` only to the application's own origins.
- Name server spans `METHOD <route template>`, operations `subject.operation`,
  and SQL statements by their summary. Keep names low-cardinality; put ids in
  attributes.
- Record ids, never secrets, tokens, cookies, headers, query strings, email
  addresses, or text a visitor typed.
- Log with the active span, so every record carries its trace; errors are
  `exception` log records and fail their span.
- Carry `traceparent` in the attributes of anything asynchronous, such as a
  queued message, so its consumer continues the trace.
- Report errors to Sentry through its SDK only, errors only, linked as above.

## Before real traffic

The relay accepts anyone's requests, and both Lambdas answer their Function
URLs directly, bypassing CloudFront. Before launch, add a rate-based AWS WAF
rule on `/api/v1/signals/*` (or a CloudFront flat-rate plan, which includes
one), and make CloudFront add a secret origin header that Argo and Web require,
so no request skips the edge.

## Querying

In Axiom, a trace is its spans in the traces dataset, and every record of one
visit shares `session.id`:

```kusto
['ftll-production-traces']
| where kind == 'server'
| summarize percentile(duration, 95), count() by ['service.name'], ['attributes.http.route']
```

```kusto
['ftll-production-logs']
| where ['attributes.session.id'] == '<session id>'
| order by _time asc
```
