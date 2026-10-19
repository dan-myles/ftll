import { Action } from "alchemy"
import { Array as Arr, Effect, Order, Redacted, Schema } from "effect"
import { createHash } from "node:crypto"
import { readFile } from "node:fs/promises"

/*
 * `flags/manifest.json` owns flag keys and fail-closed defaults; PostHog owns
 * live values and targeting. Every deploy publishes into its account's own
 * project: it creates missing flags disabled and never edits or deletes an
 * existing one. Bump `revision` when a policy change must
 * rerun publishing without a key change.
 */
const manifest = new URL("../../flags/manifest.json", import.meta.url)
const revision = 1

const Manifest = Schema.Struct({
  flags: Schema.Record(
    Schema.String,
    Schema.Struct({
      flagType: Schema.Literal("boolean"),
      defaultValue: Schema.Literal(false),
      description: Schema.optional(Schema.String),
    }),
  ),
})

const Target = Schema.Struct({
  host: Schema.String,
  project: Schema.NonEmptyString,
  keys: Schema.Array(
    Schema.String.check(
      Schema.isMaxLength(400),
      Schema.isPattern(/^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/u),
    ),
  ),
})

const Page = Schema.Struct({
  results: Schema.Array(
    Schema.Struct({
      key: Schema.String,
      archived: Schema.optional(Schema.Boolean),
      deleted: Schema.optional(Schema.Boolean),
    }),
  ),
})

/** Call the PostHog management API, keeping the key and vendor bodies out of failures. */
const request = Effect.fn("flags.request")(function* (
  token: Redacted.Redacted<string>,
  url: URL,
  init?: RequestInit,
) {
  const response = yield* Effect.tryPromise({
    try: (signal) =>
      fetch(url, {
        ...init,
        headers: {
          ...init?.headers,
          Authorization: `Bearer ${Redacted.value(token)}`,
        },
        redirect: "error",
        signal,
      }),
    catch: () =>
      new Error("PostHog management request failed; credentials withheld."),
  })

  if (!response.ok) {
    return yield* Effect.fail(
      new Error(
        `PostHog ${init?.method ?? "GET"} failed with status ${response.status}.`,
      ),
    )
  }
  return response
})

/** List the flags whose key matches, case-insensitively, in one archive state. */
const read = Effect.fn("flags.read")(function* (
  token: Redacted.Redacted<string>,
  endpoint: URL,
  key: string,
  archived: boolean,
) {
  const url = new URL(endpoint)
  url.searchParams.set("key", key)
  url.searchParams.set("archived", String(archived))
  url.searchParams.set("limit", "2")

  const response = yield* request(token, url)
  const body = yield* Effect.tryPromise({
    try: (): Promise<unknown> => response.json(),
    catch: () =>
      new Error("PostHog returned an invalid feature flag response."),
  })
  const page = yield* Schema.decodeUnknownEffect(Page)(body).pipe(
    Effect.mapError(
      () => new Error("PostHog returned an invalid feature flag response."),
    ),
  )
  return page.results
})

/** The publishing target and the key that authorizes it. */
interface Publication {
  host: string
  project: string
  keys: readonly string[]
  digest: string
  token: Redacted.Redacted<string>
}

/**
 * Create each missing manifest flag in PostHog, disabled.
 *
 * @remarks
 * Existing flags keep their operator-owned rollout. A deleted, archived, or
 * case-conflicting key fails the deploy instead of silently creating a
 * duplicate. Alchemy runs this only when the digest changes or on `--force`,
 * and removing a stage never removes live flags.
 */
const EnsureFlags = Action("EnsureFlags", (input: Publication) =>
  Effect.gen(function* () {
    const endpoint = new URL(
      `/api/projects/${encodeURIComponent(input.project)}/feature_flags/`,
      input.host,
    )

    for (const key of input.keys) {
      const current = yield* read(input.token, endpoint, key, false)

      const exact = current.find((flag) => flag.key === key)
      if (exact?.deleted || exact?.archived) {
        return yield* Effect.fail(
          new Error(
            `PostHog flag "${key}" is deleted or archived. Restore it or declare a new key.`,
          ),
        )
      }
      if (exact) {
        continue
      }
      if (current.length > 0) {
        return yield* Effect.fail(
          new Error(
            `PostHog has a flag that differs from "${key}" only by letter case. Flag keys must match exactly.`,
          ),
        )
      }

      const archived = yield* read(input.token, endpoint, key, true)
      if (archived.length > 0) {
        return yield* Effect.fail(
          new Error(
            `PostHog flag "${key}" is archived. Restore it or declare a new key.`,
          ),
        )
      }

      yield* request(input.token, endpoint, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          key,
          active: false,
          filters: { groups: [{ properties: [], rollout_percentage: 100 }] },
          tags: ["managed-by:ftll"],
        }),
      })
    }

    return input.digest
  }),
)

/**
 * Register the publishing Action for the manifest's flags.
 *
 * @remarks
 * Sorted keys, the target, and `revision` form the digest, so description-only
 * manifest edits do not rerun it. The key is a separate Redacted input that
 * plans never print.
 */
export const declareFlags = Effect.fn("flags.declare")(function* (target: {
  host: string
  project: string
  token: Redacted.Redacted<string>
}) {
  const contents = yield* Effect.tryPromise({
    try: async (): Promise<unknown> =>
      JSON.parse(await readFile(manifest, "utf-8")),
    catch: () => new Error("Could not read flags/manifest.json."),
  })
  const declared = yield* Schema.decodeUnknownEffect(Manifest)(contents).pipe(
    Effect.mapError(
      () =>
        new Error(
          "flags/manifest.json must declare boolean flags with defaultValue false.",
        ),
    ),
  )

  const url = URL.parse(target.host)
  if (url?.protocol !== "https:" || url.username || url.password) {
    return yield* Effect.fail(
      new Error("POSTHOG_API_HOST must be an HTTPS URL without credentials."),
    )
  }

  const config = yield* Schema.decodeUnknownEffect(Target)({
    host: target.host,
    project: target.project,
    keys: Arr.sort(Object.keys(declared.flags), Order.String),
  }).pipe(
    Effect.mapError(() => new Error("Invalid PostHog target or flag keys.")),
  )
  const digest = createHash("sha256")
    .update(JSON.stringify({ revision, ...config }))
    .digest("hex")

  return yield* EnsureFlags({ ...config, digest, token: target.token })
})
