import type { Account } from "#infra/lib/stage.ts"

import { Stack } from "alchemy"
import * as AWS from "alchemy/AWS"
import * as Axiom from "alchemy/Axiom"
import * as Cloudflare from "alchemy/Cloudflare"
import { all, interpolate, map } from "alchemy/Output"
import * as RemovalPolicy from "alchemy/RemovalPolicy"
import { DateTime, Effect, Layer, Option, Redacted } from "effect"

import { Backend } from "#infra/backend/stack.ts"
import { generated } from "#infra/env.generated.ts"
import { name as stack } from "#infra/frontend/stack.ts"
import { revision } from "#infra/lib/revision.ts"
import { deployment } from "#infra/lib/stage.ts"
import { resourceAttributes, traceView } from "#infra/lib/telemetry.ts"
import * as EAS from "#infra/providers/eas.ts"
import * as Sentry from "#infra/providers/sentry.ts"

/*
 * Web owns the public origin and routes /api to Argo's persisted same-stage
 * output. The Router exists before Web so its URL can configure SSR without
 * feeding frontend outputs back into the backend stack. `alchemy dev` emulates
 * the same Router on a local port in front of Vite and the local Argo, so dev
 * routes exactly like production; only the scheme is plain HTTP.
 */
export default Stack(
  stack,
  {
    providers: Layer.mergeAll(
      AWS.providers(),
      Axiom.providers(),
      Cloudflare.providers(),
      EAS.providers(),
      Sentry.providers(),
    ),
    state: AWS.state(),
  },
  Effect.gen(function* () {
    const env = yield* generated
    const backend = yield* Backend
    const here = yield* deployment()
    const { stage } = here
    const shipped = yield* revision().pipe(Effect.orDie)

    /*
     * Where the site answers in the cloud, from its account's domain: the
     * production and staging stages serve APP_DOMAIN itself, production
     * redirecting `www` there, and every development stage serves
     * `<stage>.<APP_DOMAIN>`, such as `pr-12.preview.example.com`, under the
     * account's wildcard certificate. The Router's URL, and with it Web's
     * origin and the WorkOS callback, becomes `https://<name>`, and CloudFront's
     * generated URL keeps answering. The certificate is requested by hand, so
     * it arrives by ARN, and `dns: false` leaves the names to the Cloudflare
     * records below. A local run, or an account without a domain, has none.
     */
    const given = new Set([
      Option.isSome(env.APP_DOMAIN),
      Option.isSome(env.APP_DOMAIN_CERTIFICATE_ARN),
      Option.isSome(env.CLOUDFLARE_ZONE_ID),
      Option.isSome(env.CLOUDFLARE_ACCOUNT_ID),
      Option.isSome(env.CLOUDFLARE_API_TOKEN),
    ])
    if (!here.local && given.size > 1) {
      return yield* Effect.die(
        new Error(
          "Set APP_DOMAIN, APP_DOMAIN_CERTIFICATE_ARN, CLOUDFLARE_ZONE_ID, CLOUDFLARE_ACCOUNT_ID, and CLOUDFLARE_API_TOKEN together",
        ),
      )
    }
    const site = Option.all({
      domain: env.APP_DOMAIN,
      cert: env.APP_DOMAIN_CERTIFICATE_ARN,
      zone: env.CLOUDFLARE_ZONE_ID,
    }).pipe(
      Option.filter(() => !here.local),
      Option.map(({ domain, cert, zone }) => ({
        name:
          here.account === "development" ? `${here.slug}.${domain}` : domain,
        www: here.account === "production" ? `www.${domain}` : undefined,
        cert,
        zone,
      })),
    )
    const label = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/u
    if (
      Option.isSome(site) &&
      here.account === "development" &&
      !label.test(here.slug)
    ) {
      return yield* Effect.die(
        new Error(
          `Stage ${stage} cannot name ${site.value.name}: use up to 63 letters, digits, and inner hyphens`,
        ),
      )
    }

    /*
     * The Router takes a URL route's host from a string URL but stores a
     * deploy-time output as given, and both CloudFront and the emulator need
     * a bare host, so the route gets Argo's host: its Function URL's in the
     * cloud, and the `localhost` port cargo-lambda serves it on under
     * `alchemy dev`, plain HTTP.
     */
    const router = yield* AWS.Website.Router("Router", {
      domain: Option.getOrUndefined(
        Option.map(site, ({ name, www, cert }) => ({
          name,
          redirects: www ? [www] : [],
          cert,
          dns: false as const,
        })),
      ),
      routes: {
        "/api/*": {
          url: map(backend.api, (api) => new URL(api).host),
          origin: here.local ? { protocol: "http" } : undefined,
        },
      },
      /*
       * Alchemy overwrites forwarded host. In the cloud, Argo's Function URL
       * sets the https scheme itself, and CloudFront Functions may not set
       * X-Forwarded-Proto (the request fails with FunctionValidationError), so
       * only the plain-http emulator injects it.
       */
      edge: here.local
        ? {
            viewerRequest: {
              injection: `event.request.headers["x-forwarded-proto"] = { value: "http" };`,
            },
          }
        : undefined,
    })

    /*
     * Cloudflare publishes the site's names, each a DNS-only CNAME to the
     * distribution, and removing the stage deletes them. Proxying would put a
     * second CDN, with its own TLS, in front of CloudFront; Cloudflare
     * flattens the CNAME at the zone apex.
     */
    if (Option.isSome(site)) {
      const { name, www, zone } = site.value
      yield* Cloudflare.DNS.Record("SiteRecord", {
        zoneId: zone,
        name,
        type: "CNAME",
        content: router.distribution.domainName,
        proxied: false,
      })
      if (www) {
        yield* Cloudflare.DNS.Record("WwwRecord", {
          zoneId: zone,
          name: www,
          type: "CNAME",
          content: router.distribution.domainName,
          proxied: false,
        })
      }
    }

    /*
     * Production reports to `ftll-web`, and every other stage shares
     * its account's `ftll-web-<account>`, where the environment tells
     * them apart. Sentry projects are retained by default, so removing a
     * stage never deletes one. Web's build uploads its source maps to the same
     * project. Alchemy runs that
     * Vite build in this process and gives it no environment of its own, so
     * the slug reaches Sentry's plugin as SENTRY_PROJECT, beside the deploy's
     * SENTRY_ORG and SENTRY_AUTH_TOKEN.
     */
    const project =
      here.account === "production" ? "ftll-web" : `ftll-web-${here.account}`
    const errors = yield* Sentry.Project("Errors", {
      slug: project,
      platform: "javascript-react",
    })
    process.env.SENTRY_PROJECT = project

    /*
     * Web exports its page traces and errors to its account's shared datasets,
     * which the backend stack declares, so a page and the Argo calls it
     * makes share one trace. Web mints its own ingest-only token for those
     * datasets; removing the stage deletes it. Each deploy leaves a marker,
     * as Argo's do.
     */
    const datasets = all(backend.traces.dataset, backend.logs.dataset)
    const ingest = yield* Axiom.ApiToken("Ingest", {
      name: `ftll-${stage}-web-ingest`,
      description: `Ingest-only token for FTLL ${stage} web telemetry`,
      datasetCapabilities: map(datasets, ([traces, logs]) => ({
        [traces]: { ingest: ["create" as const] },
        [logs]: { ingest: ["create" as const] },
      })),
    })
    const now = DateTime.formatIso(yield* DateTime.now)
    yield* Axiom.Annotation(`Deploy-${shipped.version}`, {
      type: "deploy",
      title: `web ${stage} ${shipped.version.slice(0, 7)}`,
      datasets,
      time: now,
      url: `${shipped.repository}/commit/${shipped.commit}`,
    }).pipe(RemovalPolicy.retain())

    const view = map(backend.traces.dataset, (dataset) =>
      traceView(env.AXIOM_ORG_ID, dataset),
    )
    const { secrets } = yield* Effect.promise(
      () => import("#infra/lib/secrets.ts"),
    )
    // arm64 at 1024 MB like Argo; Web's server bundle is plain JavaScript.
    // Web reads its environment as given, so every value it derives from the
    // Router's URL is bound here.
    const callback = interpolate`${router.url}/api/v1/auth/callback`
    yield* AWS.Website.TanStackStart("Web", {
      architecture: "arm64",
      memorySize: 1024,
      domain: { router },
      env: {
        ...(yield* secrets("web").pipe(Effect.orDie)),
        APP_ORIGIN: router.url,
        WORKOS_REDIRECT_URI: callback,
        OTEL_EXPORTER_OTLP_TRACES_ENDPOINT: backend.traces.endpoint,
        OTEL_EXPORTER_OTLP_HEADERS: map(ingest.token, (token) =>
          Redacted.make(`authorization=Bearer%20${Redacted.value(token)}`),
        ),
        OTEL_EXPORTER_OTLP_TRACES_HEADERS: map(
          backend.traces.dataset,
          (dataset) => `x-axiom-dataset=${dataset}`,
        ),
        OTEL_EXPORTER_OTLP_LOGS_ENDPOINT: backend.logs.endpoint,
        OTEL_EXPORTER_OTLP_LOGS_HEADERS: map(
          backend.logs.dataset,
          (dataset) => `x-axiom-dataset=${dataset}`,
        ),
        OTEL_RESOURCE_ATTRIBUTES: resourceAttributes(here, shipped),
        SENTRY_DSN: errors.dsn,
        SENTRY_ENVIRONMENT: stage,
        SENTRY_RELEASE: shipped.version,
        TRACE_VIEW_URL: view,
      },
      rootDir: "../apps/web/",
    })

    /*
     * The emulated Router listens on every interface, so under `alchemy dev`
     * other tailnet devices reach it on this machine's Tailscale name. Argo
     * derives the sign-in callback from the request's host, so that name
     * needs no binding of its own; only WorkOS must allow its callback.
     */
    const tailnet = Option.match(
      Option.filter(env.TAILNET_HOST, () => here.local),
      {
        onNone: () => ({}),
        onSome: (host) => ({
          tailnet: map(interpolate`${router.url}`, (url) =>
            url.replace("//localhost:", `//${host}:`),
          ),
        }),
      },
    )

    /*
     * The native app is built outside the stacks, against this stage's
     * Router. It reports its errors to `ftll-native` in production and to its
     * account's `ftll-native-<account>` elsewhere, like Web, but straight to
     * Sentry: the native SDK sends crashes itself, and no ad blocker sits in
     * an app. `task native` reads the outputs below.
     */
    const nativeProject =
      here.account === "production"
        ? "ftll-native"
        : `ftll-native-${here.account}`
    const nativeErrors = yield* Sentry.Project("NativeErrors", {
      slug: nativeProject,
      platform: "react-native",
    })

    /*
     * EAS builds of the native app read the account's values from the EAS
     * environment their profile names: `production` for `prod`, and
     * `preview` for every development stage in the cloud, which all write
     * the same values. A pull request's build adds its own stage's origin
     * (see .github/workflows/preview.yml); production's is the Router's.
     * Sentry's build tools read the organization, project, and token from
     * the build's environment to upload source maps; the token is the
     * deploy's and stays secret to builds. Without an Expo project and token
     * nothing is written.
     */
    const eas = Option.all({
      projectId: env.EAS_PROJECT_ID,
      token: env.EXPO_TOKEN,
    }).pipe(Option.filter(() => !here.local))
    const environments: Partial<Record<Account, EAS.Environment>> = {
      production: "production",
      development: "preview",
    }
    const environment = environments[here.account]
    if (Option.isSome(eas) && environment) {
      const { projectId } = eas.value
      const stored = yield* secrets("native").pipe(Effect.orDie)
      const values = {
        WORKOS_NATIVE_CLIENT_ID: stored.WORKOS_NATIVE_CLIENT_ID,
        SENTRY_DSN: nativeErrors.dsn,
        TRACE_VIEW_URL: view,
        SENTRY_ORG: env.SENTRY_ORG,
        SENTRY_PROJECT: nativeProject,
        ...(environment === "production" && {
          APP_ORIGIN: router.url,
          SENTRY_ENVIRONMENT: stage,
        }),
      }
      for (const [name, value] of Object.entries(values)) {
        if (value === undefined) {
          return yield* Effect.die(
            new Error(`The native app's ${name} has no value`),
          )
        }
        yield* EAS.EnvironmentVariable(`Eas${name}`, {
          projectId,
          environment,
          name,
          value,
          visibility: "PUBLIC",
        })
      }
      yield* EAS.EnvironmentVariable("EasSENTRY_AUTH_TOKEN", {
        projectId,
        environment,
        name: "SENTRY_AUTH_TOKEN",
        value: env.SENTRY_AUTH_TOKEN,
        visibility: "SECRET",
      })
    }

    // Scripts read these through `Outputs` in frontend/stack.ts.
    return {
      url: router.url,
      ...tailnet,
      callback,
      logout: interpolate`${router.url}/`,
      native: { dsn: nativeErrors.dsn, traceView: view },
    }
  }),
)
