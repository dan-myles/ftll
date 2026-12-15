import type { CustomPromisifyLegacy } from "node:util"

import { Action } from "alchemy"
import { Config, Effect, Redacted } from "effect"
import { execFile } from "node:child_process"
import { createHash } from "node:crypto"
import { readFile, rm } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { promisify } from "node:util"

import { PRESET, SITE_DIR } from "#infra/lib/config.ts"

const command: CustomPromisifyLegacy<typeof execFile.__promisify__> = execFile
const run = promisify(command)
const infra = fileURLToPath(new URL("..", import.meta.url))
const web = path.join(infra, "..")
const site = path.join(infra, SITE_DIR)
const vercel = path.join(infra, "node_modules", ".bin", "vercel")
const OUTPUT_LIMIT = 16 * 1024 * 1024
const BUILD_TIMEOUT = 10 * 60 * 1000

/** What the site's build reads: its own files, the shared tooling and the lockfile. */
const INPUTS = [
  "apps/site",
  "tooling",
  "package.json",
  "bun.lock",
  "bunfig.toml",
]

interface Release {
  /** The stage's project, `VERCEL_PROJECT_ID`. */
  projectId: string
  /** The project's account, `VERCEL_ORG_ID`. */
  accountId: string
  /** Production target, or a preview deployment. */
  production: boolean
  /** {@link digest} when the stack was planned. */
  digest: string
}

const failure = (message: string) => (cause: unknown) =>
  new Error(
    `${message}\n${
      cause instanceof Error && "stderr" in cause
        ? String(cause.stderr).trim().slice(-4000)
        : String(cause)
    }`,
  )

/**
 * A hash of every file the build reads, tracked or not (ignored files such
 * as node_modules and build output excluded), so a deploy runs again exactly
 * when the site could build differently.
 */
export const digest = Effect.fn("deploy.digest")(function* () {
  const { stdout } = yield* Effect.tryPromise({
    try: async (signal) =>
      await run(
        "git",
        [
          "ls-files",
          "-z",
          "--cached",
          "--others",
          "--exclude-standard",
          "--",
          ...INPUTS,
        ],
        { cwd: web, maxBuffer: OUTPUT_LIMIT, signal },
      ),
    catch: failure("Could not list the site's files."),
  })
  const files = [...new Set(stdout.split("\0").filter(Boolean))].toSorted()
  const hash = createHash("sha256")
  for (const file of files) {
    const body = yield* Effect.tryPromise({
      try: async () => await readFile(path.join(web, file)).catch(() => null),
      catch: failure(`Could not read ${file}.`),
    })
    // A file listed but deleted in the worktree hashes as absent.
    hash.update(
      `${file}\0${body ? createHash("sha256").update(body).digest("hex") : "-"}\0`,
    )
  }
  return hash.digest("hex")
})

/**
 * Builds the site with Nitro's Vercel preset and uploads `.vercel/output`
 * with `vercel deploy --prebuilt`, the path Vercel documents for external
 * pipelines. The token reaches the CLI through its environment, never argv.
 */
export const Deploy = Action("Vercel.Deploy", (input: Release) =>
  Effect.gen(function* () {
    if ((yield* digest()) !== input.digest) {
      return yield* Effect.fail(
        new Error("The site changed after planning; plan again."),
      )
    }
    const token = yield* Config.Redacted("VERCEL_TOKEN")
    const env = {
      ...process.env,
      NITRO_PRESET: PRESET,
      VERCEL_TOKEN: Redacted.value(token),
      VERCEL_ORG_ID: input.accountId,
      VERCEL_PROJECT_ID: input.projectId,
      VERCEL_TELEMETRY_DISABLED: "1",
    }

    yield* Effect.tryPromise({
      try: async () => {
        await rm(path.join(site, ".vercel", "output"), {
          recursive: true,
          force: true,
        })
      },
      catch: failure("Could not clear the last build."),
    })
    yield* Effect.tryPromise({
      try: async (signal) =>
        await run("bun", ["run", "build"], {
          cwd: site,
          env: { ...env, VERCEL_TOKEN: "" },
          maxBuffer: OUTPUT_LIMIT,
          timeout: BUILD_TIMEOUT,
          signal,
        }),
      catch: failure("The site's build failed."),
    })

    const args = [
      "deploy",
      "--prebuilt",
      "--yes",
      ...(input.production ? ["--prod"] : []),
    ]
    const { stdout } = yield* Effect.tryPromise({
      try: async (signal) =>
        await run(vercel, args, {
          cwd: site,
          env,
          maxBuffer: OUTPUT_LIMIT,
          timeout: BUILD_TIMEOUT,
          signal,
        }),
      catch: failure("vercel deploy failed."),
    })
    // The CLI prints the deployment's URL as the last line of stdout.
    const url = stdout.trim().split("\n").at(-1)?.trim() ?? ""
    if (!url.startsWith("https://")) {
      return yield* Effect.fail(
        new Error("vercel deploy printed no deployment URL."),
      )
    }
    return { url }
  }),
)
