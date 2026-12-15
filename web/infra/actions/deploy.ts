import type { CustomPromisifyLegacy } from "node:util"

import { Action } from "alchemy"
import { Config, Effect, Redacted } from "effect"
import { execFile } from "node:child_process"
import { createHash } from "node:crypto"
import { appendFile, mkdir, open, readFile, rm } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { promisify } from "node:util"

import { PRESET, SITE_DIR } from "#infra/lib/config.ts"

const command: CustomPromisifyLegacy<typeof execFile.__promisify__> = execFile
const run = promisify(command)
const infra = fileURLToPath(new URL("..", import.meta.url))
const web = path.join(infra, "..")
const site = path.join(infra, SITE_DIR)
const LOCK = path.join(site, ".vercel", "deploy.lock")
const OUTPUT_LIMIT = 16 * 1024 * 1024
// Together under the workflow's 30 minutes, so each fails with its own
// message before the job is killed.
const BUILD_TIMEOUT = 8 * 60 * 1000
const DEPLOY_TIMEOUT = 10 * 60 * 1000

/** A deployment URL alone on its line, as `vercel deploy` prints it. */
const DEPLOYMENT_URL =
  /^https:\/\/[a-z0-9-]+(?:\.[a-z0-9-]+)*\.vercel\.app\/?$/u

/**
 * The deployment's URL from `vercel deploy`'s stdout: the last line that is
 * a `*.vercel.app` URL and nothing else, so output printed after it (a
 * notice, an update hint) can't fail a deploy that already happened.
 */
export const deploymentUrl = (stdout: string) =>
  stdout
    .split("\n")
    .map((line) => line.trim())
    .findLast((line) => DEPLOYMENT_URL.test(line))

/** What the site's build reads: its own files, the shared tooling and the lockfile. */
const INPUTS = [
  "apps/site",
  "tooling",
  "package.json",
  "bun.lock",
  "bunfig.toml",
]

interface Release {
  /** The project, `VERCEL_PROJECT_ID` (`prj_…`). */
  projectId: string
  /** The team that owns it, `VERCEL_ORG_ID` (`team_…`). */
  orgId: string
  /** Production target, or a preview deployment. */
  production: boolean
  /** {@link digest} when the stack was planned. */
  digest: string
  /** Recorded on the deployment with `--meta`: which commit, from which run. */
  meta: Record<string, string>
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

const alive = (pid: number) => {
  try {
    process.kill(pid, 0)
    return true
  } catch {
    return false
  }
}

/**
 * One deploy at a time per checkout: the build writes one `.vercel/output`.
 * The lock names its process, so a deploy that was killed leaves a lock the
 * next one finds dead and takes over. CI also serializes per stage with a
 * workflow `concurrency` group.
 */
/** Creates the lock file; `false` when it already exists. */
const take = async () => {
  try {
    const handle = await open(LOCK, "wx")
    await handle.writeFile(String(process.pid))
    await handle.close()
    return true
  } catch (error) {
    if (error instanceof Error && "code" in error && error.code === "EEXIST") {
      return false
    }
    throw error
  }
}

const lock = Effect.acquireRelease(
  Effect.tryPromise({
    try: async () => {
      await mkdir(path.dirname(LOCK), { recursive: true })
      if (await take()) {
        return
      }
      const holder = Number(await readFile(LOCK, "utf-8").catch(() => "0"))
      if (holder > 0 && alive(holder)) {
        throw new Error(
          `Another deploy (process ${holder}) is running in this checkout.`,
        )
      }
      // The holder died mid-deploy: take its lock over, once.
      await rm(LOCK, { force: true })
      if (!(await take())) {
        throw new Error(`Another deploy took ${LOCK} first.`)
      }
    },
    catch: (error) =>
      error instanceof Error ? error : new Error(String(error)),
  }),
  () =>
    Effect.promise(async () => {
      await rm(LOCK, { force: true })
    }),
)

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
    yield* lock
    const token = yield* Config.Redacted("VERCEL_TOKEN")
    // Tests swap in a stand-in CLI; nothing else sets it.
    const vercel = yield* Config.String("FTLL_VERCEL_CLI").pipe(
      Config.withDefault(path.join(infra, "node_modules", ".bin", "vercel")),
    )
    const env: NodeJS.ProcessEnv = {
      ...process.env,
      NITRO_PRESET: PRESET,
      VERCEL_TOKEN: Redacted.value(token),
      VERCEL_ORG_ID: input.orgId,
      VERCEL_PROJECT_ID: input.projectId,
      VERCEL_TELEMETRY_DISABLED: "1",
    }
    // The build runs third-party code (Vite, Nitro, plugins): it gets no
    // Vercel token and no way to request a GitHub OIDC token.
    const {
      VERCEL_TOKEN: _token,
      ACTIONS_ID_TOKEN_REQUEST_TOKEN: _request,
      ACTIONS_ID_TOKEN_REQUEST_URL: _requestUrl,
      ...buildEnv
    } = env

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
          env: buildEnv,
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
      ...Object.entries(input.meta).flatMap(([key, value]) => [
        "--meta",
        `${key}=${value}`,
      ]),
    ]
    const { stdout } = yield* Effect.tryPromise({
      try: async (signal) =>
        await run(vercel, args, {
          cwd: site,
          env,
          maxBuffer: OUTPUT_LIMIT,
          timeout: DEPLOY_TIMEOUT,
          signal,
        }),
      catch: failure("vercel deploy failed."),
    })
    const url = deploymentUrl(stdout)
    if (url === undefined) {
      return yield* Effect.fail(
        new Error("vercel deploy printed no deployment URL."),
      )
    }
    // In CI, the job summary names the deployment next to its commit. The
    // deploy has already happened, so a failed write only warns.
    const summary = process.env.GITHUB_STEP_SUMMARY
    if (summary !== undefined && summary !== "") {
      yield* Effect.tryPromise({
        try: async () => {
          await appendFile(summary, `\nDeployment: ${url}\n`)
        },
        catch: failure("Could not write the job summary."),
      }).pipe(
        Effect.catch((error) =>
          Effect.logWarning(`${error.message} The deployment is ${url}.`),
        ),
      )
    }
    return { url }
  }).pipe(Effect.scoped),
)
