import * as AdoptPolicy from "alchemy/AdoptPolicy"
import * as AWS from "alchemy/AWS"
import * as Axiom from "alchemy/Axiom"
import * as Command from "alchemy/Command"
import { all, interpolate, map } from "alchemy/Output"
import * as Planetscale from "alchemy/Planetscale"
import * as RemovalPolicy from "alchemy/RemovalPolicy"
import { DateTime, Duration, Effect, Layer, Option, Redacted } from "effect"

import { declareFlags } from "#infra/actions/flags.ts"
import { declareSchema } from "#infra/actions/schema.ts"
import { Backend, port } from "#infra/backend/stack.ts"
import { generated } from "#infra/env.generated.ts"
import { revision } from "#infra/lib/revision.ts"
import { secrets } from "#infra/lib/secrets.ts"
import { deployment } from "#infra/lib/stage.ts"
import { resourceAttributes, traceView } from "#infra/lib/telemetry.ts"
import * as Hookdeck from "#infra/providers/hookdeck.ts"
import * as Sentry from "#infra/providers/sentry.ts"
import * as WorkOS from "#infra/providers/workos.ts"

/*
 * Argo owns the API and its stage's database branch, roles, and schema. Web
 * deploys independently and reads this stack's persisted API URL. Argo needs no
 * frontend configuration. Argo is a Rust service built into a Lambda container
 * image from the repository root, so the Cargo workspace is in the build
 * context; `docker/lambda.Dockerfile` builds any service named by `SERVICE`.
 * Polar products are configured in Polar's dashboard, not deployed from here.
 */
export default Backend.make(
  {
    providers: Layer.mergeAll(
      AWS.providers(),
      Axiom.providers(),
      Planetscale.providers(),
      Hookdeck.providers(),
      Sentry.providers(),
      WorkOS.providers(),
    ),
    state: AWS.state(),
  },
  Effect.gen(function* () {
    // Fail on a missing deploy input before planning anything.
    const env = yield* generated
    const here = yield* deployment()
    const { stage, slug } = here
    const shipped = yield* revision().pipe(Effect.orDie)

    /*
     * `ftll` was created by hand, with its size and region, and no
     * stack owns it. Production uses its default `main` branch; every
     * other stage gets an empty branch named after it, sized by
     * PlanetScale. Removing a stage deletes its branch and roles, never
     * `main` or its data.
     */
    const database = "ftll"
    const branch =
      here.account === "production"
        ? "main"
        : yield* Planetscale.PostgresBranch("Branch", { database, name: slug })

    // The owner role changes the schema for Atlas; Argo only reads and writes rows.
    const owner = yield* Planetscale.PostgresRole("OwnerRole", {
      database,
      branch,
      inheritedRoles: ["postgres"],
    })
    const app = yield* Planetscale.PostgresRole("ArgoRole", {
      database,
      branch,
      inheritedRoles: ["pg_read_all_data", "pg_write_all_data"],
    })

    /*
     * The stage, never dev mode, picks how the schema arrives: staging and
     * production apply the committed migrations, and every other stage
     * builds a new branch from them, then pushes `schema.sql`. Argo waits
     * for either.
     */
    const schema = yield* declareSchema(here.release, owner.connectionUrl).pipe(
      Effect.orDie,
    )

    /*
     * Each account's deploy credentials name its own PostHog project, so
     * every deploy publishes the manifest's flags into the project its Argo
     * reads.
     */
    yield* declareFlags({
      host: env.POSTHOG_API_HOST,
      project: env.POSTHOG_PROJECT_ID,
      token: env.POSTHOG_PERSONAL_API_KEY,
    }).pipe(Effect.orDie)

    /*
     * Like every vendor, Sentry has one project per AWS account, shared by
     * the account's stages: production reports to `ftll-argo`, and the
     * others to `ftll-argo-<account>`, where the environment tells
     * stages apart. Sentry projects are retained by default, so removing a
     * stage never deletes one.
     */
    const errors = yield* Sentry.Project("Errors", {
      slug:
        here.account === "production"
          ? "ftll-argo"
          : `ftll-argo-${here.account}`,
      platform: "rust",
    })

    /*
     * Every stage in an AWS account shares that account's pair of Axiom
     * datasets, in that account's organization: `prod` writes to
     * `ftll-production-*`, and every other stage, cloud or local, to
     * `ftll-development-*`. The
     * whole system writes to one pair because Axiom shows a trace only
     * within one dataset; `deployment.name` and `deployment.environment.name`
     * tell stages apart. Whichever stage deploys first creates the pair and
     * the rest adopt it, with identical props, and no stage's removal
     * deletes it. Each stage mints its own ingest-only token for the pair,
     * which its removal deletes, so no operator handles one. Web mints its
     * own token, so Argo's never leaves the stack.
     */
    const pair = {
      traces: `ftll-${here.account}-traces`,
      logs: `ftll-${here.account}-logs`,
    }
    const traces = yield* Axiom.Dataset("Traces", {
      name: pair.traces,
      kind: "otel:traces:v1",
      description: `FTLL ${here.account} traces, shared by its stages`,
    }).pipe(AdoptPolicy.adopt(), RemovalPolicy.retain())
    const logs = yield* Axiom.Dataset("Logs", {
      name: pair.logs,
      kind: "otel:logs:v1",
      description: `FTLL ${here.account} logs, shared by its stages`,
    }).pipe(AdoptPolicy.adopt(), RemovalPolicy.retain())
    const ingest = yield* Axiom.ApiToken("Ingest", {
      name: `ftll-${slug}-argo-ingest`,
      description: `Ingest-only token for FTLL ${stage} telemetry`,
      // Plain names, not the datasets' outputs: a token's scope can't be
      // updated, and Alchemy only replaces it when the new scope is already
      // resolved while it plans.
      datasetCapabilities: {
        [pair.traces]: { ingest: ["create"] },
        [pair.logs]: { ingest: ["create"] },
      },
    })

    /*
     * A deploy marker on both datasets, so a chart shows which commit a
     * change in latency or errors followed. Markers outlive the deploy that
     * made them: each is retained when the next deploy declares its own.
     */
    const now = DateTime.formatIso(yield* DateTime.now)
    yield* Axiom.Annotation(`Deploy-${shipped.version}`, {
      type: "deploy",
      title: `argo ${stage} ${shipped.version.slice(0, 7)}`,
      datasets: all(traces.name, logs.name),
      time: now,
      url: `${shipped.repository}/commit/${shipped.commit}`,
    }).pipe(RemovalPolicy.retain())

    /*
     * Production alerts on failing and slow requests of every service,
     * grouped by service. Polylane adds its notifier to every monitor; name
     * it in AXIOM_POLYLANE_NOTIFIER_ID so a deploy keeps it. Axiom validates
     * a monitor's query against the fields its dataset has seen, and the
     * first deploy declares them before any span arrives, so every field
     * goes through column_ifexists.
     */
    if (here.account === "production") {
      const notifierIds = Option.toArray(env.AXIOM_POLYLANE_NOTIFIER_ID)
      yield* Axiom.Monitor("FailingRequests", {
        name: "Failing requests",
        description: "Server spans that failed, per service.",
        type: "Threshold",
        operator: "Above",
        threshold: 5,
        intervalMinutes: 5,
        rangeMinutes: 5,
        notifyByGroup: true,
        notifierIds,
        aplQuery: interpolate`['${traces.name}'] | where column_ifexists('kind', '') == 'server' and column_ifexists('status.code', '') == 'ERROR' | summarize count() by bin_auto(_time), service = column_ifexists('service.name', '')`,
      })
      yield* Axiom.Monitor("SlowRequests", {
        name: "Slow requests",
        description: "Server spans slower than one second, per service.",
        type: "Threshold",
        operator: "Above",
        threshold: 10,
        intervalMinutes: 5,
        rangeMinutes: 5,
        notifyByGroup: true,
        notifierIds,
        aplQuery: interpolate`['${traces.name}'] | where column_ifexists('kind', '') == 'server' and column_ifexists('duration', timespan(0)) > 1s | summarize count() by bin_auto(_time), service = column_ifexists('service.name', '')`,
      })
    }

    /*
     * Vendors deliver webhooks to Hookdeck, never to a stage. Each account's
     * Hookdeck project has one source per vendor, registered as that
     * vendor's webhook endpoint; it verifies the vendor's signature, then
     * relays every delivery to every stage of the account, signed with the
     * project's secret, which Argo verifies instead. Whichever stage deploys
     * first creates the source, the WorkOS endpoint, and the alert, the rest
     * find them, and no stage's removal deletes them. Laptops share one CLI
     * connection that every `task dev` listens on; each cloud stage relays
     * to its own Argo below.
     */
    const stored = yield* secrets("argo").pipe(Effect.orDie)
    const key = stored.WORKOS_WEB_API_KEY
    if (!key) {
      return yield* Effect.die(
        new Error("Argo's schema lost WORKOS_WEB_API_KEY"),
      )
    }
    const source = yield* Hookdeck.Source("WorkosSource", {
      name: "workos",
      vendor: "WORKOS",
    })
    const endpoint = yield* WorkOS.WebhookEndpoint("WorkosEndpoint", {
      key,
      url: source.url,
      events: ["user.created", "user.updated", "user.deleted"],
    })
    yield* Hookdeck.Verification("WorkosVerification", {
      source: source.id,
      vendor: "WORKOS",
      secret: endpoint.secret,
    })
    yield* Hookdeck.Alert("FailedDeliveries", {
      name: "argo-failed-deliveries",
      connections: "argo-*",
    })
    if (here.account === "development") {
      yield* Hookdeck.Connection("Laptops", {
        name: "laptops",
        source: source.id,
        destination: { path: "/api/v1/webhooks/workos" },
      }).pipe(RemovalPolicy.retain())
    }

    /*
     * Argo's schema values, its pooled database URL, and the schema digest
     * it waits for: reading the digest makes Argo depend on the schema
     * Action, so a failed schema change blocks the code that expects it.
     * Every secret stays Redacted so plans never print it. The stage names
     * the deployment on every span and log Argo exports, the environment of
     * every issue it reports, and, outside production, the tag on every
     * Polar customer it creates, since the account's stages share one Polar
     * sandbox.
     */
    const environment = {
      ...stored,
      DATABASE_URL: app.connectionUrlPooled,
      OTEL_EXPORTER_OTLP_TRACES_ENDPOINT: traces.otelTracesEndpoint,
      OTEL_EXPORTER_OTLP_LOGS_ENDPOINT: logs.otelLogsEndpoint,
      OTEL_EXPORTER_OTLP_HEADERS: map(ingest.token, (token) =>
        Redacted.make(`authorization=Bearer%20${Redacted.value(token)}`),
      ),
      OTEL_EXPORTER_OTLP_TRACES_HEADERS: map(
        traces.name,
        (name) => `x-axiom-dataset=${name}`,
      ),
      OTEL_EXPORTER_OTLP_LOGS_HEADERS: map(
        logs.name,
        (name) => `x-axiom-dataset=${name}`,
      ),
      OTEL_RESOURCE_ATTRIBUTES: resourceAttributes(here, shipped),
      ...(here.account === "production" ? {} : { POLAR_CUSTOMER_TAG: stage }),
      SCHEMA: schema,
      SENTRY_DSN: errors.dsn,
      SENTRY_ENVIRONMENT: stage,
      SENTRY_RELEASE: shipped.version,
      TRACE_VIEW_URL: map(traces.name, (dataset) =>
        traceView(env.AXIOM_ORG_ID, dataset),
      ),
    }

    /*
     * Under `alchemy dev`, cargo-lambda runs Argo on this machine instead of
     * the emulator: it emulates Lambda's runtime API, serves Argo's Function
     * URL at its root, and rebuilds and restarts Argo in debug mode whenever
     * its code changes, so no container image is built. Argo still starts
     * through the same Lambda adapter as in the cloud, on its stage's `port`.
     * `task dev` runs the cargo-lambda that mise.toml pins.
     */
    if (here.local) {
      yield* Command.Dev("Argo", {
        command: `cargo lambda watch --package argo --bin argo --invoke-port ${port(stage)}`,
        cwd: "..",
        env: environment,
      })

      return {
        api: `http://localhost:${port(stage)}`,
        traces: { dataset: traces.name, endpoint: traces.otelTracesEndpoint },
        logs: { dataset: logs.name, endpoint: logs.otelLogsEndpoint },
      }
    }

    /*
     * In the cloud, Argo is a container image built from the repository root.
     * Lambda's CPU scales with memory, and AWS's 128 MB default leaves too
     * little for startup and TLS handshakes; both Lambdas run arm64 at
     * 1024 MB.
     */
    const argo = yield* AWS.Lambda.Function("Argo", {
      image: {
        context: "..",
        dockerfile: "docker/lambda.Dockerfile",
        buildArgs: { SERVICE: "argo" },
      },
      architecture: "arm64",
      memorySize: 1024,
      functionUrl: true,
      timeout: Duration.seconds(60),
      env: environment,
    })

    const api = map(argo.functionUrl, (url) => {
      if (!url) {
        throw new Error("Argo did not produce a Function URL")
      }
      return url
    })

    /*
     * Hookdeck retries a failed delivery with exponential backoff: doubling
     * from five minutes, eight retries span about a day before the alert
     * fires. Removing the stage deletes its connection.
     */
    yield* Hookdeck.Connection("Webhooks", {
      name: `argo-${slug}`,
      source: source.id,
      destination: {
        url: map(api, (url) => new URL("api/v1/webhooks/workos", url).href),
      },
      retry: { interval: "5 minutes", count: 8 },
    })

    return {
      api,
      traces: { dataset: traces.name, endpoint: traces.otelTracesEndpoint },
      logs: { dataset: logs.name, endpoint: logs.otelLogsEndpoint },
    }
  }),
)
