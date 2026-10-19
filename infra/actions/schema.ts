import type { Output } from "alchemy/Output"

import { Action } from "alchemy"
import { Effect, Redacted } from "effect"
import { spawn } from "node:child_process"
import { createHash } from "node:crypto"
import { once } from "node:events"
import { readFile } from "node:fs/promises"
import { fileURLToPath } from "node:url"

/*
 * Atlas brings each stage's branch to `db/schema.sql`. Staging and production
 * apply the versioned migrations in `db/migrations`. Every other stage builds
 * a new, empty branch from those same migrations, so its columns sit in
 * production's order, then pushes `schema.sql` declaratively on every deploy
 * for the changes no migration holds yet. Each Action's input carries a digest
 * of the files it delivers and the owner role's URL, so unchanged files on the
 * same branch skip the Action and a new branch or file runs it again.
 */
const directory = new URL("../../db/", import.meta.url)

const fingerprint = Effect.fn("schema.fingerprint")((files: string[]) =>
  Effect.forEach(files, (file) =>
    Effect.tryPromise({
      catch: () => new Error(`Could not read db/${file}.`),
      try: () => readFile(new URL(file, directory), "utf-8"),
    }),
  ).pipe(
    Effect.map((sources) =>
      createHash("sha256").update(sources.join("\0")).digest("hex"),
    ),
  ),
)

/** Fail when the delivered files changed between planning and applying. */
const unchanged = Effect.fn("schema.unchanged")(function* (
  files: string[],
  digest: string,
) {
  if ((yield* fingerprint(files)) !== digest) {
    return yield* Effect.fail(
      new Error(
        `${files.map((file) => `db/${file}`).join(" or ")} changed after planning; plan again.`,
      ),
    )
  }
})

/** The planned file digest and the owner-role database it targets. */
interface Delivery {
  digest: string
  url: Redacted.Redacted<string>
}

/**
 * Run one Atlas command against the delivery's database and return what it
 * printed.
 *
 * @remarks
 * Atlas holds its own advisory lock, so concurrent deployments serialize. The
 * child is stopped before the Action settles on failure or interruption.
 * Diagnostics keep Atlas's failing statement but never the connection URL.
 */
const atlas = Effect.fn("schema.atlas")(function* (
  args: string[],
  input: Delivery,
) {
  const url = Redacted.value(input.url)
  const { password } = new URL(url)

  return yield* Effect.acquireUseRelease(
    Effect.try({
      catch: () => new Error("Could not start Atlas."),
      try: () => {
        const child = spawn(
          "atlas",
          [...args, "--config", "file://atlas.hcl"],
          {
            cwd: fileURLToPath(directory),
            // Only pass the target and the process settings Atlas needs; Docker
            // finds its daemon through the contexts under HOME.
            env: {
              ATLAS_NO_UPDATE_NOTIFIER: "1",
              DATABASE_URL: url,
              HOME: process.env.HOME,
              NO_COLOR: "1",
              PATH: process.env.PATH,
              TMPDIR: process.env.TMPDIR,
            },
            stdio: ["ignore", "pipe", "pipe"],
          },
        )

        let output = ""
        const collect = (chunk: string) => {
          output = `${output}${chunk}`.slice(-4096)
        }
        child.stdout.setEncoding("utf-8").on("data", collect)
        child.stderr.setEncoding("utf-8").on("data", collect)

        return { child, read: () => output }
      },
    }),
    ({ child, read }) =>
      // `once` rejects on the child's error event, which is how a missing binary surfaces.
      Effect.tryPromise({
        catch: () =>
          new Error(
            "Could not run Atlas. Run task install on the deploy host.",
          ),
        try: async () => {
          const [code, signal]: (number | string | null)[] = await once(
            child,
            "close",
          )
          return code === 0 && signal === null
        },
      }).pipe(
        Effect.flatMap((ok) => {
          if (ok) {
            return Effect.succeed(read())
          }

          const detail = read()
            .replaceAll(url, "[database url]")
            .replaceAll(password || "[database url]", "[redacted]")
            .trim()
          return Effect.fail(
            new Error(`Atlas could not update the database.\n${detail}`),
          )
        }),
      ),
    // Wait for termination; escalate if Atlas ignores graceful cancellation.
    ({ child }) =>
      Effect.promise(async () => {
        const running =
          child.pid !== undefined &&
          child.exitCode === null &&
          child.signalCode === null
        if (!running) {
          return
        }

        const closed = once(child, "close")
        child.kill("SIGTERM")
        const timeout = setTimeout(() => child.kill("SIGKILL"), 5000)
        timeout.unref()
        await closed
        clearTimeout(timeout)
      }),
  )
})

const migrations = ["migrations/atlas.sum"]
const declared = ["migrations/atlas.sum", "schema.sql"]

/**
 * Apply the committed migrations. `atlas.sum` hashes every migration file, and
 * Atlas refuses a directory that no longer matches it; an already-migrated
 * database is a no-op.
 */
const ApplyMigrations = Action("ApplyMigrations", (input: Delivery) =>
  Effect.gen(function* () {
    yield* unchanged(migrations, input.digest)
    yield* atlas(["migrate", "apply", "--env", "migrate"], input)
    return input.digest
  }),
)

/**
 * Bring a development branch to `schema.sql`, approving every change,
 * destructive ones included. A branch without tables is new: it first gets
 * the committed migrations, recorded as applied, so its columns sit in
 * production's order. Afterwards only the declarative push runs, because the
 * push may already have made a later migration's change. Atlas plans the push
 * against a scratch Docker Postgres, so the deploy host needs Docker.
 */
const PushSchema = Action("PushSchema", (input: Delivery) =>
  Effect.gen(function* () {
    yield* unchanged(declared, input.digest)

    const tables = yield* atlas(
      [
        "schema",
        "inspect",
        "--env",
        "push",
        "--format",
        "{{ range .Realm.Schemas }}{{ len .Tables }}{{ end }}",
      ],
      input,
    )
    if (tables.trim().split("\n").at(-1) === "0") {
      yield* atlas(["migrate", "apply", "--env", "migrate"], input)
    }

    yield* atlas(["schema", "apply", "--env", "push", "--auto-approve"], input)
    return input.digest
  }),
)

/**
 * Register the Action that brings a branch to the current schema: versioned
 * migrations for release stages, migrations then a declarative push for the
 * rest. Its digest output gates the resources that read it.
 */
export const declareSchema = Effect.fn("schema.declare")(function* (
  release: boolean,
  url: Output<Redacted.Redacted<string>>,
) {
  if (release) {
    return yield* ApplyMigrations({
      digest: yield* fingerprint(migrations),
      url,
    })
  }

  return yield* PushSchema({ digest: yield* fingerprint(declared), url })
})
