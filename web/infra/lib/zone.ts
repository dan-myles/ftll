import { Config, Data, Effect, Redacted, Schema } from "effect"

import { APEX, WWW } from "#infra/lib/config.ts"

/*
 * Read-only views of the ftll.io zone over Cloudflare's REST API, for the
 * domain stack's guard and the `dns:*` scripts. Writes go through Alchemy
 * (domain stack) or the one-record `dns:release`/`dns:restore` scripts.
 */

const API = "https://api.cloudflare.com/client/v4"
const TIMEOUT_MS = 30_000
const PAGE = 500

export const ZoneError = Data.TaggedError("Zone.Error")<{ message: string }>

export const ZoneRecord = Schema.Struct({
  id: Schema.String,
  name: Schema.String,
  type: Schema.String,
  content: Schema.String,
  ttl: Schema.Number,
  proxied: Schema.optional(Schema.Boolean),
  priority: Schema.optional(Schema.Number),
  comment: Schema.optional(Schema.NullOr(Schema.String)),
  tags: Schema.optional(Schema.Array(Schema.String)),
})
export type ZoneRecord = typeof ZoneRecord.Type

const Page = Schema.Struct({
  success: Schema.Boolean,
  result: Schema.Array(ZoneRecord),
  result_info: Schema.optional(Schema.Struct({ total_pages: Schema.Number })),
})

const Answer = Schema.Struct({
  success: Schema.Boolean,
  errors: Schema.optional(Schema.Array(Schema.Unknown)),
})

/** The zone id and the token, from Alchemy's secrets or the environment. */
export const credentials = Effect.gen(function* () {
  const zone = yield* Config.String("CLOUDFLARE_ZONE_ID")
  const token = yield* Config.Redacted("CLOUDFLARE_API_TOKEN")
  return { zone, token }
}).pipe(
  Effect.mapError(
    () =>
      new ZoneError({
        message:
          "Set CLOUDFLARE_ZONE_ID and CLOUDFLARE_API_TOKEN (docs/web/DEPLOY.md).",
      }),
  ),
)

export const call = Effect.fn("zone.call")(function* (
  path: string,
  init?: RequestInit,
) {
  const { zone, token } = yield* credentials
  const headers = new Headers(init?.headers)
  headers.set("Authorization", `Bearer ${Redacted.value(token)}`)
  headers.set("Content-Type", "application/json")
  const method = init?.method ?? "GET"
  const url = `${API}/zones/${encodeURIComponent(zone)}${path}`
  const response = yield* Effect.tryPromise({
    try: async (signal) =>
      await fetch(url, {
        ...init,
        headers,
        signal: AbortSignal.any([signal, AbortSignal.timeout(TIMEOUT_MS)]),
      }),
    catch: () =>
      new ZoneError({
        message: `Cloudflare ${method} ${path} failed to send; token withheld.`,
      }),
  })
  const body = yield* Effect.tryPromise({
    try: async (): Promise<unknown> => await response.json(),
    catch: () =>
      new ZoneError({
        message: `Cloudflare returned invalid JSON for ${path}.`,
      }),
  })
  if (!response.ok) {
    return yield* Effect.fail(
      new ZoneError({
        message: `Cloudflare ${method} ${path} failed with ${response.status}: ${JSON.stringify(body).slice(0, 500)}`,
      }),
    )
  }
  return body
})

/** Every record in the zone, page by page. */
export const listRecords = Effect.fn("zone.list")(function* () {
  const records: ZoneRecord[] = []
  for (let page = 1; ; page += 1) {
    const answer = yield* Schema.decodeUnknownEffect(Page)(
      yield* call(`/dns_records?per_page=${PAGE}&page=${page}`),
    )
    records.push(...answer.result)
    if (page >= (answer.result_info?.total_pages ?? 1)) {
      return records
    }
  }
})

/** The record types that decide where a name's web traffic goes. */
const ADDRESS = new Set(["A", "AAAA", "CNAME"])

/** The names the domain stack manages; nothing else in the zone is touched. */
export const MANAGED = [APEX, WWW] as const

/**
 * Address records at ftll.io or www.ftll.io that Alchemy didn't create.
 * Cloudflare's Alchemy resource writes "Managed by Alchemy (<FQN>)" as each
 * record's comment unless told otherwise; the domain stack never overrides
 * it, so a record without it belongs to someone else.
 */
export const foreignAddresses = (records: readonly ZoneRecord[]) =>
  records.filter(
    (record) =>
      MANAGED.some((name) => name === record.name) &&
      ADDRESS.has(record.type) &&
      !(record.comment ?? "").startsWith("Managed by Alchemy ("),
  )

export const checkAnswer = Effect.fn("zone.answer")(function* (body: unknown) {
  const answer = yield* Schema.decodeUnknownEffect(Answer)(body)
  return answer.success
    ? answer
    : yield* Effect.fail(
        new ZoneError({
          message: `Cloudflare refused: ${JSON.stringify(answer.errors)}`,
        }),
      )
})
