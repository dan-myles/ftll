import { isResolved, Resource } from "alchemy"
import * as Provider from "alchemy/Provider"
import { Duration, Effect, Layer, Redacted, Schema } from "effect"

import { generated } from "#infra/env.generated.ts"

/*
 * Alchemy has no Hookdeck provider, so this one declares Hookdeck's event
 * gateway through its REST API, in the project HOOKDECK_API_KEY belongs to:
 * each AWS account has its own project, as it has its own WorkOS environment.
 * A source is the one URL a vendor delivers to; a connection relays its
 * deliveries to one destination, so a source with several connections fans
 * out. Every stage of an account shares its sources, found by name before one
 * is created and retained when a stage is removed; each stage owns only its
 * own connection.
 */
const api = "https://api.hookdeck.com/2026-09-01"

/** What a source verifies deliveries with; each is one of Hookdeck's source types. */
export type Vendor = "WORKOS" | "POLAR"

const Found = Schema.Struct({
  id: Schema.String,
  name: Schema.String,
  url: Schema.String,
})

const Page = Schema.Struct({ models: Schema.Array(Found) })

const Connected = Schema.Struct({
  id: Schema.String,
  destination: Schema.Struct({ id: Schema.String }),
})

const Identified = Schema.Struct({ id: Schema.String })

const Rejected = Schema.Struct({ data: Schema.Array(Schema.String) })

const client = Effect.gen(function* () {
  const env = yield* generated

  /** Call Hookdeck's API; failures keep the key and response bodies out. */
  return Effect.fn("hookdeck.request")(function* (
    path: string,
    init?: RequestInit,
  ) {
    const response = yield* Effect.tryPromise({
      try: (signal) =>
        fetch(`${api}${path}`, {
          ...init,
          headers: {
            ...init?.headers,
            Authorization: `Bearer ${Redacted.value(env.HOOKDECK_API_KEY)}`,
            "Content-Type": "application/json",
          },
          signal,
        }),
      catch: () => new Error("Hookdeck API request failed; key withheld."),
    })

    if (response.status === 404) {
      return
    }
    // Validation errors list what was wrong, never a submitted value.
    if (!response.ok) {
      const reasons = yield* Effect.tryPromise((): Promise<unknown> =>
        response.json(),
      ).pipe(
        Effect.flatMap(Schema.decodeUnknownEffect(Rejected)),
        Effect.map((body) => ` ${body.data.join("; ")}`),
        Effect.orElseSucceed(() => ""),
      )
      return yield* Effect.fail(
        new Error(
          `Hookdeck ${init?.method ?? "GET"} ${path} failed with status ${response.status}.${reasons}`,
        ),
      )
    }
    return yield* Effect.tryPromise({
      try: (): Promise<unknown> => response.json(),
      catch: () => new Error(`Hookdeck returned invalid JSON for ${path}.`),
    })
  })
})

export interface SourceProps {
  /** The source's name, unique in its project. Changing it creates a new source. */
  name: string
  /** The vendor whose signature the source verifies, fixed when it is created. */
  vendor: Vendor
}

export type Source = Resource<
  "Hookdeck.Source",
  SourceProps,
  {
    id: string
    name: string
    /** The URL to register with the vendor. It is not a secret. */
    url: string
  },
  never,
  Providers
>

/**
 * A Hookdeck source: the URL one vendor delivers to.
 *
 * @remarks
 * Sources are retained by default, since every stage of an account shares
 * them. Its verification is a separate {@link Verification}, because the
 * vendor's signing secret only exists once the vendor knows the source's URL.
 */
export const Source = Resource<Source>("Hookdeck.Source", {
  defaultRemovalPolicy: "retain",
})

export interface VerificationProps {
  /** The id of the source to verify deliveries on. */
  source: string
  /** The vendor that signs them. */
  vendor: Vendor
  /** The vendor's signing secret for the source's URL. */
  secret: Redacted.Redacted<string>
}

export type Verification = Resource<
  "Hookdeck.Verification",
  VerificationProps,
  { source: string },
  never,
  Providers
>

/**
 * Has a source check its vendor's signature on every delivery, rejecting the
 * rest before any connection relays them.
 *
 * @remarks
 * Retained with its source; removing it would let unsigned deliveries
 * through to every stage.
 */
export const Verification = Resource<Verification>("Hookdeck.Verification", {
  defaultRemovalPolicy: "retain",
})

export interface ConnectionProps {
  /** The connection's name, also its destination's. Changing it creates a new one. */
  name: string
  /** The id of the source it relays. */
  source: string
  /**
   * Where deliveries go: an HTTP endpoint, or the path every `hookdeck listen`
   * session attached to it forwards to on its own machine.
   */
  destination: { url: string } | { path: string }
  /**
   * Retry failed deliveries with exponential backoff, starting at `interval`.
   * Without it, a failed delivery waits for a manual retry.
   */
  retry?: { interval: Duration.Input; count: number }
}

export type Connection = Resource<
  "Hookdeck.Connection",
  ConnectionProps,
  { id: string; destination: string },
  never,
  Providers
>

/**
 * A Hookdeck connection relaying one source's deliveries to one destination,
 * signed with the project's secret.
 *
 * @remarks
 * Removing the resource deletes the connection and its destination.
 */
export const Connection = Resource<Connection>("Hookdeck.Connection")

export interface AlertProps {
  /** The alert's name, unique in its project. */
  name: string
  /** Connection names to watch; `*` is a wildcard. */
  connections: string
}

export type Alert = Resource<
  "Hookdeck.Alert",
  AlertProps,
  { id: string },
  never,
  Providers
>

/**
 * Emails every project member when a delivery on a matching connection has
 * failed its last retry.
 *
 * @remarks
 * Retained by default, since every stage of an account shares it.
 */
export const Alert = Resource<Alert>("Hookdeck.Alert", {
  defaultRemovalPolicy: "retain",
})

export class Providers extends Provider.ProviderCollection<Providers>()(
  "Hookdeck",
) {}

const SourceProvider = () =>
  Provider.effect(
    Source,
    Effect.gen(function* () {
      const request = yield* client

      /** The named source, or `undefined` when the project has none. */
      const find = Effect.fn("hookdeck.source.find")(function* (name: string) {
        const page = yield* Schema.decodeUnknownEffect(Page)(
          yield* request(`/sources?name=${encodeURIComponent(name)}`),
        )
        return page.models[0]
      })

      return {
        stables: ["id", "name", "url"],
        diff: ({ news, output }) =>
          Effect.succeed(
            isResolved(news) && output && news.name !== output.name
              ? ({ action: "replace" } as const)
              : undefined,
          ),
        read: Effect.fn(function* ({ olds, output }) {
          const name = output?.name ?? olds?.name
          if (!name) {
            return
          }
          return yield* find(name)
        }),
        // Another stage may already have created the shared source. Its type
        // and verification are left alone, so a deploy never drops them.
        reconcile: Effect.fn(function* ({ news }) {
          const existing = yield* find(news.name)
          if (existing) {
            return existing
          }
          return yield* Schema.decodeUnknownEffect(Found)(
            yield* request("/sources", {
              method: "POST",
              body: JSON.stringify({ name: news.name, type: news.vendor }),
            }),
          )
        }),
        delete: Effect.fn(function* ({ output }) {
          yield* request(`/sources/${output.id}`, { method: "DELETE" })
        }),
      }
    }),
  )

const VerificationProvider = () =>
  Provider.effect(
    Verification,
    Effect.gen(function* () {
      const request = yield* client

      return {
        stables: ["source"],
        reconcile: Effect.fn(function* ({ news }) {
          yield* request(`/sources/${news.source}`, {
            method: "PUT",
            body: JSON.stringify({
              type: news.vendor,
              config: {
                auth: { webhook_secret_key: Redacted.value(news.secret) },
              },
            }),
          })
          return { source: news.source }
        }),
        delete: Effect.fn(function* ({ output, olds }) {
          yield* request(`/sources/${output.source}`, {
            method: "PUT",
            body: JSON.stringify({ type: olds.vendor, config: { auth: null } }),
          })
        }),
      }
    }),
  )

const ConnectionProvider = () =>
  Provider.effect(
    Connection,
    Effect.gen(function* () {
      const request = yield* client

      return {
        stables: ["id", "destination"],
        diff: ({ news, output, olds }) =>
          Effect.succeed(
            isResolved(news) &&
              output &&
              (news.name !== olds.name || news.source !== olds.source)
              ? ({ action: "replace" } as const)
              : undefined,
          ),
        // PUT upserts the connection and its destination by name.
        reconcile: Effect.fn(function* ({ news }) {
          const config =
            "url" in news.destination
              ? { url: news.destination.url }
              : { path: news.destination.path }
          const rules = news.retry
            ? [
                {
                  type: "retry",
                  strategy: "exponential",
                  interval: Duration.toMillis(
                    Duration.fromInputUnsafe(news.retry.interval),
                  ),
                  count: news.retry.count,
                },
              ]
            : []
          const connection = yield* Schema.decodeUnknownEffect(Connected)(
            yield* request("/connections", {
              method: "PUT",
              body: JSON.stringify({
                name: news.name,
                source_id: news.source,
                destination: {
                  name: news.name,
                  type: "url" in news.destination ? "HTTP" : "CLI",
                  config: {
                    ...config,
                    auth_type: "HOOKDECK_SIGNATURE",
                    auth: {},
                  },
                },
                rules,
              }),
            }),
          )
          return { id: connection.id, destination: connection.destination.id }
        }),
        delete: Effect.fn(function* ({ output }) {
          yield* request(`/connections/${output.id}`, { method: "DELETE" })
          yield* request(`/destinations/${output.destination}`, {
            method: "DELETE",
          })
        }),
      }
    }),
  )

const AlertProvider = () =>
  Provider.effect(
    Alert,
    Effect.gen(function* () {
      const request = yield* client

      return {
        stables: ["id"],
        // PUT upserts the trigger by name; an empty email channel notifies
        // every member of the organization.
        reconcile: Effect.fn(function* ({ news }) {
          return yield* Schema.decodeUnknownEffect(Identified)(
            yield* request("/issue-triggers", {
              method: "PUT",
              body: JSON.stringify({
                name: news.name,
                type: "delivery",
                configs: {
                  strategy: "final_attempt",
                  connections: news.connections,
                },
                channels: { email: {} },
              }),
            }),
          )
        }),
        delete: Effect.fn(function* ({ output }) {
          yield* request(`/issue-triggers/${output.id}`, { method: "DELETE" })
        }),
      }
    }),
  )

/** The Hookdeck provider, authenticated with the deploy's HOOKDECK_API_KEY. */
export const providers = () =>
  Layer.effect(
    Providers,
    Provider.collection([Source, Verification, Connection, Alert]),
  ).pipe(
    Layer.provide(
      Layer.mergeAll(
        SourceProvider(),
        VerificationProvider(),
        ConnectionProvider(),
        AlertProvider(),
      ),
    ),
  )
