import { isResolved, Resource } from "alchemy"
import * as Provider from "alchemy/Provider"
import { Effect, Layer, Redacted, Schema } from "effect"

/*
 * Alchemy has no WorkOS provider, so this one declares the WorkOS webhook
 * endpoint through WorkOS's REST API, in the environment the given API key
 * belongs to: each AWS account's stored key names its own environment. The
 * endpoint is found by URL before one is created, because every stage of an
 * account shares it, and WorkOS returns its signing secret on every read.
 */
const api = "https://api.workos.com"

const Endpoint = Schema.Struct({
  id: Schema.String,
  endpoint_url: Schema.String,
  secret: Schema.String,
  events: Schema.Array(Schema.String),
})

const Endpoints = Schema.Struct({ data: Schema.Array(Endpoint) })

export interface WebhookEndpointProps {
  /** An API key of the WorkOS environment to deliver from. */
  key: Redacted.Redacted<string>
  /** Where WorkOS delivers. Changing it creates a new endpoint. */
  url: string
  /** The event types delivered, such as `user.created`. */
  events: string[]
}

export type WebhookEndpoint = Resource<
  "WorkOS.WebhookEndpoint",
  WebhookEndpointProps,
  {
    id: string
    url: string
    /** The secret WorkOS signs deliveries with. */
    secret: Redacted.Redacted<string>
  },
  never,
  Providers
>

/**
 * A WorkOS webhook endpoint and its signing secret.
 *
 * @remarks
 * Endpoints are retained by default, since every stage of an account shares
 * one.
 */
export const WebhookEndpoint = Resource<WebhookEndpoint>(
  "WorkOS.WebhookEndpoint",
  { defaultRemovalPolicy: "retain" },
)

export class Providers extends Provider.ProviderCollection<Providers>()(
  "WorkOS",
) {}

/** Call WorkOS's API; failures keep the key and response bodies out. */
const request = Effect.fn("workos.request")(function* (
  key: Redacted.Redacted<string>,
  path: string,
  init?: RequestInit,
) {
  const response = yield* Effect.tryPromise({
    try: (signal) =>
      fetch(`${api}${path}`, {
        ...init,
        headers: {
          ...init?.headers,
          Authorization: `Bearer ${Redacted.value(key)}`,
          "Content-Type": "application/json",
        },
        signal,
      }),
    catch: () => new Error("WorkOS API request failed; key withheld."),
  })

  if (response.status === 404) {
    return
  }
  if (!response.ok) {
    return yield* Effect.fail(
      new Error(
        `WorkOS ${init?.method ?? "GET"} ${path} failed with status ${response.status}.`,
      ),
    )
  }
  if (response.status === 202 || response.status === 204) {
    return null
  }
  return yield* Effect.tryPromise({
    try: (): Promise<unknown> => response.json(),
    catch: () => new Error(`WorkOS returned invalid JSON for ${path}.`),
  })
})

/** The endpoint delivering to `url`, or `undefined` when there is none. */
const find = Effect.fn("workos.webhook.find")(function* (
  key: Redacted.Redacted<string>,
  url: string,
) {
  const page = yield* Schema.decodeUnknownEffect(Endpoints)(
    yield* request(key, "/webhook_endpoints?limit=100"),
  )
  return page.data.find((endpoint) => endpoint.endpoint_url === url)
})

const attributes = (endpoint: typeof Endpoint.Type) => ({
  id: endpoint.id,
  url: endpoint.endpoint_url,
  secret: Redacted.make(endpoint.secret),
})

const WebhookEndpointProvider = () =>
  Provider.succeed(WebhookEndpoint, {
    stables: ["id", "url"],
    diff: ({ news, output }) =>
      Effect.succeed(
        isResolved(news) && output && news.url !== output.url
          ? ({ action: "replace" } as const)
          : undefined,
      ),
    read: Effect.fn(function* ({ olds, output }) {
      if (!olds) {
        return
      }
      const found = yield* find(olds.key, output?.url ?? olds.url)
      return found && attributes(found)
    }),
    reconcile: Effect.fn(function* ({ news }) {
      const existing = yield* find(news.key, news.url)
      const same =
        existing &&
        existing.events.length === news.events.length &&
        news.events.every((event) => existing.events.includes(event))
      if (existing && same) {
        return attributes(existing)
      }

      const body = yield* request(
        news.key,
        existing ? `/webhook_endpoints/${existing.id}` : "/webhook_endpoints",
        {
          method: existing ? "PATCH" : "POST",
          body: JSON.stringify({ endpoint_url: news.url, events: news.events }),
        },
      )
      return attributes(yield* Schema.decodeUnknownEffect(Endpoint)(body))
    }),
    delete: Effect.fn(function* ({ olds, output }) {
      yield* request(olds.key, `/webhook_endpoints/${output.id}`, {
        method: "DELETE",
      })
    }),
  })

/** The WorkOS provider; each resource authenticates with its own key. */
export const providers = () =>
  Layer.effect(Providers, Provider.collection([WebhookEndpoint])).pipe(
    Layer.provide(WebhookEndpointProvider()),
  )
