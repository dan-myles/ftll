import type { ChildProcess } from "node:child_process"

import { afterAll, beforeAll, expect, test } from "bun:test"
import { spawn } from "node:child_process"
import { once } from "node:events"
import { existsSync } from "node:fs"
import { chmod, mkdtemp, readFile, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import path from "node:path"

import { deploymentUrl } from "#infra/actions/deploy.ts"

/*
 * The production release as CI runs it, through Alchemy's real CLI and the
 * site's real build, with a stand-in for the Vercel CLI and API. It checks
 * the release on clean runners: no state carried between runs, two runs at
 * once, a run killed mid-deploy and then re-run, and bad identifiers. No
 * credentials and no network beyond localhost.
 */

const infra = path.join(import.meta.dir, "..")
const LIMIT_MS = 60_000
const PROJECT = "prj_ftllsite"
const ORG = "team_dansprojects"
const TIP = "a".repeat(40)
const RUN = "b".repeat(40)

interface Invocation {
  argv: string[]
  org: string
  project: string
  token: string
  preset: string
}

let dir = ""
let cli = ""
let log = ""
const api: string[] = []
const vercel = Bun.serve({
  port: 0,
  fetch(request) {
    api.push(`${request.method} ${new URL(request.url).pathname}`)
    return Response.json({ error: { code: "forbidden" } }, { status: 403 })
  },
})

// Records each call, then either prints a deployment URL or, when FAKE_HANG
// names a file, writes its pid there and blocks until it is killed.
const STAND_IN = `#!/usr/bin/env bun
import { appendFileSync, writeFileSync } from "node:fs"
appendFileSync(process.env.FAKE_LOG, JSON.stringify({
  argv: process.argv.slice(2),
  org: process.env.VERCEL_ORG_ID,
  project: process.env.VERCEL_PROJECT_ID,
  token: process.env.VERCEL_TOKEN,
  preset: process.env.NITRO_PRESET,
}) + "\\n")
if (process.env.FAKE_HANG) {
  writeFileSync(process.env.FAKE_HANG, String(process.pid))
  await new Promise(() => {})
}
console.log("https://ftll-site-abc123.vercel.app")
// Anything after the URL (a notice, an update hint) must not hide it.
console.log("> A new version of Vercel CLI is available")
`

const invocations = async (): Promise<Invocation[]> => {
  const text = await readFile(log, "utf-8").catch(() => "")
  return text
    .split("\n")
    .filter(Boolean)
    .map((line): Invocation => {
      const parsed: unknown = JSON.parse(line)
      if (
        typeof parsed !== "object" ||
        parsed === null ||
        !("argv" in parsed)
      ) {
        throw new Error(`Unexpected stand-in record: ${line}`)
      }
      // oxlint-disable-next-line typescript/no-unsafe-type-assertion -- written by STAND_IN above
      return parsed as Invocation
    })
}

const release = (env: Record<string, string> = {}) => {
  const child = spawn(
    "bun",
    [
      "x",
      "alchemy",
      "deploy",
      "--config",
      "release/index.ts",
      "--stage",
      "prod",
      "--yes",
    ],
    {
      cwd: infra,
      detached: true,
      env: {
        ...process.env,
        ALCHEMY_TELEMETRY_DISABLED: "1",
        CI: "true",
        FAKE_LOG: log,
        FTLL_VERCEL_CLI: cli,
        VERCEL_API_URL: vercel.url.origin,
        VERCEL_ORG_ID: ORG,
        VERCEL_PROJECT_ID: PROJECT,
        VERCEL_TOKEN: "short-lived-test-token",
        ...env,
      },
      stdio: ["ignore", "pipe", "pipe"],
    },
  )
  let output = ""
  child.stdout.on("data", (chunk: Buffer) => {
    output += chunk.toString()
  })
  child.stderr.on("data", (chunk: Buffer) => {
    output += chunk.toString()
  })
  running.add(child)
  const done = (async () => {
    await once(child, "close")
    running.delete(child)
    return { code: child.exitCode, output }
  })()
  return { child, done }
}

/**
 * Waits for `file` to exist: a condition, checked every 25 ms, that only a
 * hang keeps false past the limit. (fs.watch missed the event on macOS.)
 */
const appears = async (file: string, until = Date.now() + LIMIT_MS) => {
  if (existsSync(file)) {
    return
  }
  if (Date.now() > until) {
    throw new Error(`${file} never appeared`)
  }
  await Bun.sleep(25)
  await appears(file, until)
}

/** Kills a run and everything it started, as a cancelled CI job would. */
const killGroup = (pid: number | undefined) => {
  if (pid !== undefined) {
    try {
      process.kill(-pid, "SIGKILL")
    } catch {
      // Already gone.
    }
  }
}

const running = new Set<ChildProcess>()

beforeAll(async () => {
  dir = await mkdtemp(path.join(tmpdir(), "ftll-release-"))
  cli = path.join(dir, "vercel")
  log = path.join(dir, "calls.jsonl")
  await writeFile(cli, STAND_IN)
  await chmod(cli, 0o755)
})

afterAll(async () => {
  // A failed assertion must not leave a hung run holding the deploy lock.
  for (const child of running) {
    killGroup(child.pid)
  }
  await vercel.stop(true)
  await rm(dir, { recursive: true, force: true })
})

test(
  "each clean run deploys once to the pinned project, keeps no state and calls no project API",
  async () => {
    await rm(log, { force: true })
    // In turn, each on a fresh runner's empty state; the second as CI runs
    // it, with the commits to record and a job summary to write.
    const summary = path.join(dir, "summary.md")
    const first = await release().done
    const second = await release({
      FTLL_DEPLOY_COMMIT: TIP,
      FTLL_RUN_COMMIT: RUN,
      FTLL_RUN_ID: "4242",
      GITHUB_STEP_SUMMARY: summary,
    }).done
    for (const { code, output } of [first, second]) {
      expect(code).toBe(0)
      expect(output).not.toContain("short-lived-test-token")
    }
    const calls = await invocations()
    expect(calls).toHaveLength(2)
    expect(calls[0]?.argv).toEqual(["deploy", "--prebuilt", "--yes", "--prod"])
    expect(calls[1]?.argv).toEqual([
      "deploy",
      "--prebuilt",
      "--yes",
      "--prod",
      "--meta",
      `commit=${TIP}`,
      "--meta",
      `runCommit=${RUN}`,
      "--meta",
      "runId=4242",
    ])
    expect(await readFile(summary, "utf-8")).toContain(
      "Deployment: https://ftll-site-abc123.vercel.app",
    )
    // The function runtime is pinned, whatever Node ran the build.
    const vc: unknown = JSON.parse(
      await readFile(
        path.join(
          infra,
          "../apps/site/.vercel/output/functions/__server.func/.vc-config.json",
        ),
        "utf-8",
      ),
    )
    expect(vc).toMatchObject({ runtime: "nodejs24.x" })
    for (const call of calls) {
      expect(call).toMatchObject({
        org: ORG,
        project: PROJECT,
        token: "short-lived-test-token",
        preset: "vercel",
      })
    }
    expect(api).toEqual([])
    expect(
      existsSync(path.join(infra, ".alchemy", "state", "ftll-release")),
    ).toBe(false)
  },
  LIMIT_MS * 2,
)

test(
  "a second run during a deploy stops; a run killed mid-deploy doesn't block the next",
  async () => {
    await rm(log, { force: true })
    const marker = path.join(dir, "hanging")
    await rm(marker, { force: true })
    const first = release({ FAKE_HANG: marker })
    await appears(marker)

    const second = await release().done
    expect(second.code).not.toBe(0)
    expect(second.output).toMatch(/Another deploy \(process \d+\) is running/u)

    // Kill the first run and its stand-in outright, as a cancelled job would.
    killGroup(first.child.pid)
    await first.done
    expect(
      existsSync(path.join(infra, "../apps/site/.vercel/deploy.lock")),
    ).toBe(true)

    // Its job summary can't be written (a directory): the deploy still
    // counts, since it has happened.
    const rerun = await release({ GITHUB_STEP_SUMMARY: dir }).done
    expect(rerun.code).toBe(0)
    expect(rerun.output).toContain("Could not write the job summary.")
    // The hung call, then the re-run's; the refused run never reached the CLI.
    expect(await invocations()).toHaveLength(2)
    expect(api).toEqual([])
  },
  LIMIT_MS * 3,
)

test(
  "without a prj_ and team_ id, or with a malformed commit, it deploys nothing",
  async () => {
    await rm(log, { force: true })
    const byName = await release({ VERCEL_PROJECT_ID: "ftll" }).done
    const noTeam = await release({ VERCEL_ORG_ID: "" }).done
    const badCommit = await release({ FTLL_DEPLOY_COMMIT: "main; echo hi" })
      .done
    expect(byName.code).not.toBe(0)
    expect(noTeam.code).not.toBe(0)
    expect(badCommit.code).not.toBe(0)
    expect(await invocations()).toEqual([])
  },
  LIMIT_MS * 2,
)

test("the deployment URL is the last line that is one, whatever follows it", () => {
  expect(
    deploymentUrl(
      "Vercel CLI 68.0.0\nhttps://ftll-abc.vercel.app\n> Update available\n",
    ),
  ).toBe("https://ftll-abc.vercel.app")
  expect(deploymentUrl("https://a.vercel.app\nhttps://b-1.vercel.app/\n")).toBe(
    "https://b-1.vercel.app/",
  )
  // Not alone on its line, another host, or no URL at all.
  expect(deploymentUrl("Inspect: https://vercel.com/x/y\n")).toBeUndefined()
  expect(deploymentUrl("see https://a.vercel.app now")).toBeUndefined()
  expect(deploymentUrl("https://evil.example.com/.vercel.app")).toBeUndefined()
  expect(deploymentUrl("")).toBeUndefined()
})
