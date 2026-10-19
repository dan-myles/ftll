import { Effect, Redacted, Schema } from "effect"
import { execFile } from "node:child_process"
import { fileURLToPath } from "node:url"
import { promisify } from "node:util"

const run = promisify(execFile)

/** Varlock's JSON output: each resolved key and its value. */
const Values = Schema.fromJsonString(
  Schema.Record(Schema.String, Schema.String),
)

/**
 * Where each app's schema lives, and which of its keys the deploy resolves.
 *
 * @remarks
 * Web needs only the keys tagged `@tag(aws)`: the frontend stack binds the
 * rest itself. Argo reads its whole environment from the Lambda, so it gets
 * every key except the database URL the deploy creates. The native app's
 * stored keys go to its EAS environment, which its builds read.
 */
const apps = {
  argo: { schema: "../../services/argo/.env.schema", filter: "!DATABASE_URL" },
  native: { schema: "../../apps/native/.env.schema", filter: "#aws" },
  web: { schema: "../../apps/web/.env.schema", filter: "#aws" },
} as const

/**
 * Resolve an app's environment from its schema, reading stored secrets from
 * the stage account's Parameter Store.
 *
 * @remarks
 * Varlock loads the app's own schema, so its AWS plugin and region apply. The
 * filter keeps Varlock from validating keys the deploy creates, which do not
 * exist yet; the app validates the full set at startup. The child gets only the
 * AWS credentials and process settings, never an emulator endpoint, because
 * under `alchemy dev` the secrets still live in the real account.
 * `--skip-cache` reads current values on every run. A missing or invalid secret
 * fails with Varlock's summary, which hides sensitive values.
 */
export const secrets = Effect.fn("secrets.resolve")(function* (
  app: keyof typeof apps,
) {
  const schema = fileURLToPath(new URL(apps[app].schema, import.meta.url))

  const { stdout } = yield* Effect.tryPromise({
    try: (signal) =>
      run(
        "varlock",
        [
          "load",
          "--format",
          "json",
          "--filter",
          apps[app].filter,
          "--skip-cache",
          "--path",
          schema,
        ],
        {
          env: {
            AWS_ACCESS_KEY_ID: process.env.AWS_ACCESS_KEY_ID,
            AWS_SECRET_ACCESS_KEY: process.env.AWS_SECRET_ACCESS_KEY,
            AWS_SESSION_TOKEN: process.env.AWS_SESSION_TOKEN,
            HOME: process.env.HOME,
            NO_COLOR: "1",
            PATH: process.env.PATH,
            TMPDIR: process.env.TMPDIR,
          },
          maxBuffer: 1024 * 1024,
          signal,
        },
      ),
    catch: (cause) =>
      new Error(
        `Could not resolve ${app}'s secrets from AWS.\n${
          cause instanceof Error && "stderr" in cause
            ? String(cause.stderr).trim()
            : String(cause)
        }`,
      ),
  })

  const values = yield* Schema.decodeUnknownEffect(Values)(stdout)
  return Object.fromEntries(
    Object.entries(values).map(([key, value]) => [key, Redacted.make(value)]),
  )
})
