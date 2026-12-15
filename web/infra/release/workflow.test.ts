import { afterAll, beforeAll, expect, test } from "bun:test"
import { spawnSync } from "node:child_process"
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import path from "node:path"

/*
 * The deploy workflows, checked the way GitHub runs them: their structure
 * from the YAML, and their shell steps run with `bash -eo pipefail` against
 * stand-ins on localhost for GitHub's OIDC endpoint and Vercel's token
 * exchange, and a throwaway git repository for "main". GitHub's scheduler
 * itself (concurrency, environments) only runs for real on GitHub; these
 * tests pin what the files ask it to do.
 */

const root = path.join(import.meta.dir, "../../..")
const CALLER = ".github/workflows/web-deploy-main.yml"
const CALLED = ".github/workflows/web-deploy.yml"
const EXCHANGE = "https://api.vercel.com/login/oauth/token"
const RELEASE = "bun run --cwd infra release"

interface Step {
  name?: string
  uses?: string
  run?: string
  with?: Record<string, unknown>
}

interface Job {
  if?: string
  uses?: string
  environment?: string
  permissions?: Record<string, string>
  concurrency?: { group: string; "cancel-in-progress": boolean }
  steps?: Step[]
}

interface Workflow {
  on: Record<string, unknown>
  permissions?: Record<string, string>
  concurrency?: { group: string; "cancel-in-progress": boolean }
  jobs: Record<string, Job>
}

const load = async (file: string): Promise<Workflow> => {
  const parsed: unknown = Bun.YAML.parse(
    await readFile(path.join(root, file), "utf-8"),
  )
  // oxlint-disable-next-line typescript/no-unsafe-type-assertion -- checked field by field below
  return parsed as Workflow
}

const deployJob = async () => {
  const workflow = await load(CALLED)
  const job = workflow.jobs.deploy
  if (job === undefined) {
    throw new Error("web-deploy.yml has no deploy job")
  }
  return job
}

const step = async (name: string) => {
  const job = await deployJob()
  const found = job.steps?.find((each) => each.name === name)
  if (found?.run === undefined) {
    throw new Error(`No run step named ${name}`)
  }
  return found.run
}

let dir = ""

/**
 * Runs a step's script as GitHub does, in `cwd`, with `env` added. Async, so
 * the stand-ins in this process keep answering while it runs.
 */
const bash = async (script: string, env: Record<string, string>, cwd = dir) => {
  const child = Bun.spawn(
    ["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", script],
    {
      cwd,
      env: { PATH: process.env.PATH ?? "", HOME: dir, ...env },
      stdout: "pipe",
      stderr: "pipe",
      timeout: 60_000,
    },
  )
  const [stdout, stderr, code] = await Promise.all([
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
    child.exited,
  ])
  return { code, output: `${stdout}${stderr}` }
}

const git = (cwd: string, ...args: string[]) => {
  const result = spawnSync("git", args, { cwd, encoding: "utf-8" })
  if (result.status !== 0) {
    throw new Error(`git ${args.join(" ")}: ${result.stderr}`)
  }
  return result.stdout.trim()
}

// The stand-ins: GitHub's OIDC endpoint, and Vercel's exchange, whose
// answer each test picks.
const OIDC = "gh-oidc-token-value"
const REQUEST = "gh-request-token-value"
let vercelAnswer: () => Response = () => new Response("", { status: 500 })
const received: URLSearchParams[] = []
const server = Bun.serve({
  port: 0,
  async fetch(request) {
    const url = new URL(request.url)
    if (url.pathname === "/oidc") {
      return request.headers.get("authorization") === `bearer ${REQUEST}`
        ? Response.json({ value: OIDC })
        : new Response("", { status: 401 })
    }
    received.push(new URLSearchParams(await request.text()))
    return vercelAnswer()
  },
})

/** The deploy step, pointed at the stand-ins, with the release replaced by an env dump. */
const deployScript = async (dump: string) => {
  const script = await step("Deploy")
  expect(script).toContain(EXCHANGE)
  expect(script).toContain(RELEASE)
  return script
    .replace(EXCHANGE, `${server.url.origin}/exchange`)
    .replace(RELEASE, `env > ${JSON.stringify(dump)}`)
}

const deployEnv = {
  ACTIONS_ID_TOKEN_REQUEST_TOKEN: REQUEST,
  ACTIONS_ID_TOKEN_REQUEST_URL: `${server.url.origin}/oidc?api-version=2.0`,
  VERCEL_ORG_ID: "team_example",
  VERCEL_PROJECT_ID: "prj_example",
}

/** Lines that show `secret` other than the `::add-mask::` that hides it. */
const leaks = (output: string, secret: string) =>
  output
    .split("\n")
    .filter((line) => line.includes(secret) && line !== `::add-mask::${secret}`)

beforeAll(async () => {
  dir = await mkdtemp(path.join(tmpdir(), "ftll-workflow-"))
})

afterAll(async () => {
  await server.stop(true)
  await rm(dir, { recursive: true, force: true })
})

test("the caller triggers on main and Run workflow, and keeps re-runs and other branches out of main's queue", async () => {
  const caller = await load(CALLER)
  expect(Object.keys(caller.on)).toEqual(["push", "workflow_dispatch"])
  expect(caller.on.push).toMatchObject({ branches: ["main"] })
  expect(caller.permissions).toEqual({})
  expect(caller.concurrency?.["cancel-in-progress"]).toBe(false)
  expect(caller.concurrency?.group).toMatch(
    /^web-deploy-production-\$\{\{ github\.ref \}\}/u,
  )
  expect(caller.concurrency?.group).toContain("github.run_attempt != '1'")
  const job = caller.jobs.deploy
  expect(job?.uses).toBe("./.github/workflows/web-deploy.yml")
  expect(job?.permissions).toEqual({ contents: "read", "id-token": "write" })
  expect(job).not.toHaveProperty("secrets")
})

test("the deploy job guards itself, has its own queue, and deploys main's tip", async () => {
  const called = await load(CALLED)
  expect(Object.keys(called.on)).toEqual(["workflow_call"])
  expect(called.permissions).toEqual({})
  const job = await deployJob()
  for (const part of [
    "github.repository == 'dan-myles/ftll'",
    "github.ref == 'refs/heads/main'",
    "github.event_name == 'push' || github.event_name == 'workflow_dispatch'",
  ]) {
    expect(job.if).toContain(part)
  }
  expect(job.environment).toBe("production")
  expect(job.permissions).toEqual({ contents: "read", "id-token": "write" })
  expect(job.concurrency?.["cancel-in-progress"]).toBe(false)
  expect(job.concurrency?.group).toContain(
    "github.run_attempt == '1' && 'web-deploy-production-job'",
  )
  // A different name from the caller's, so a run never waits on itself.
  expect(job.concurrency?.group).not.toMatch(/web-deploy-production-\$\{\{/u)
  const checkout = job.steps?.find(
    (each) => each.uses?.startsWith("actions/checkout@") === true,
  )
  expect(checkout?.with).toEqual({
    ref: "refs/heads/main",
    "persist-credentials": false,
  })
  for (const each of job.steps ?? []) {
    if (each.uses !== undefined) {
      expect(each.uses).toMatch(/@[0-9a-f]{40}$/u)
    }
  }
  const install = await step("Install")
  expect(install).toContain(
    "env -u ACTIONS_ID_TOKEN_REQUEST_TOKEN -u ACTIONS_ID_TOKEN_REQUEST_URL",
  )
})

test("the first step refuses a re-run and a missing id, and passes a configured first attempt", async () => {
  const script = await step("Configuration")
  const ids = {
    VERCEL_ORG_ID: "team_example",
    VERCEL_PROJECT_ID: "prj_example",
  }
  const rerun = await bash(script, { RUN_ATTEMPT: "2", ...ids })
  expect(rerun.code).toBe(1)
  expect(rerun.output).toContain("Re-runs don't deploy")
  const missing = await bash(script, {
    RUN_ATTEMPT: "1",
    VERCEL_ORG_ID: "team_example",
  })
  expect(missing.code).toBe(1)
  expect(missing.output).toContain("Deploy not configured")
  const configured = await bash(script, { RUN_ATTEMPT: "1", ...ids })
  expect(configured.code).toBe(0)
})

test("the exchange masks both tokens and hands the release no way to mint another", async () => {
  const dump = path.join(dir, "release.env")
  received.length = 0
  vercelAnswer = () => Response.json({ access_token: "vercel-token-value" })
  const { code, output } = await bash(await deployScript(dump), deployEnv)
  expect(code).toBe(0)
  expect(output).toContain(`::add-mask::${OIDC}`)
  expect(output).toContain("::add-mask::vercel-token-value")
  expect(leaks(output, OIDC)).toEqual([])
  expect(leaks(output, "vercel-token-value")).toEqual([])
  const [sent] = received
  expect(sent?.get("subject_token")).toBe(OIDC)
  expect(sent?.get("team_id_or_slug")).toBe("team_example")
  expect(sent?.get("client_id")).toBe("cl_HYyOPBNtFMfHhaUn9L4QPfTZz6TP47bp")
  const env = await readFile(dump, "utf-8")
  expect(env).toContain("VERCEL_TOKEN=vercel-token-value")
  expect(env).not.toContain("ACTIONS_ID_TOKEN_REQUEST")
  expect(env).not.toContain(OIDC)
})

test("a refused exchange names Vercel's reason and nothing else, and deploys nothing", async () => {
  const dump = path.join(dir, "refused.env")
  await rm(dump, { force: true })
  vercelAnswer = () =>
    Response.json(
      {
        error: "invalid_grant",
        // A newline can't start a workflow command of its own.
        error_description: "No OIDC policy matched\n::warning::injected",
        // Whatever else the body holds stays out of the log.
        debug: { subject: OIDC },
      },
      { status: 400 },
    )
  const refused = await bash(await deployScript(dump), deployEnv)
  expect(refused.code).toBe(1)
  expect(refused.output).toContain(
    "Vercel issued no token::invalid_grant: No OIDC policy matched ::warning::injected.",
  )
  expect(
    refused.output
      .split("\n")
      .some((line) => line.startsWith("::warning::injected")),
  ).toBe(false)
  expect(leaks(refused.output, OIDC)).toEqual([])

  // A bare carriage return is flattened the same way.
  vercelAnswer = () =>
    Response.json(
      { error: "invalid_grant", error_description: "Mismatch\r::warning::cr" },
      { status: 400 },
    )
  const carriage = await bash(await deployScript(dump), deployEnv)
  expect(carriage.code).toBe(1)
  expect(carriage.output).toContain(
    "Vercel issued no token::invalid_grant: Mismatch ::warning::cr.",
  )
  expect(carriage.output).not.toContain("\r")

  vercelAnswer = () => new Response("<html>bad gateway</html>", { status: 502 })
  const garbled = await bash(await deployScript(dump), deployEnv)
  expect(garbled.code).toBe(1)
  expect(garbled.output).toContain("Vercel issued no token::no reason given.")
  expect(garbled.output).not.toContain("bad gateway")
  expect(await Bun.file(dump).exists()).toBe(false)
})

test("the commit step records main's tip, and refuses when the tip's deploy workflow is newer", async () => {
  // "origin": a, then b (web/ only), c (a deploy workflow change), d (web/ only).
  const origin = path.join(dir, "origin.git")
  const work = path.join(dir, "work")
  git(dir, "init", "--quiet", "--bare", "--initial-branch=main", origin)
  git(dir, "clone", "--quiet", origin, work)
  for (const [key, value] of [
    ["user.name", "test"],
    ["user.email", "test@example.com"],
  ] as const) {
    git(work, "config", key, value)
  }
  const commit = async (file: string, body: string) => {
    await Bun.write(path.join(work, file), body)
    git(work, "add", ".")
    git(work, "commit", "--quiet", "-m", file)
    git(work, "push", "--quiet", "origin", "main")
    return git(work, "rev-parse", "HEAD")
  }
  await commit(CALLED, "v1\n")
  const b = await commit("web/page.txt", "v2\n")
  const c = await commit(CALLED, "v2\n")
  const d = await commit("web/page.txt", "v3\n")
  // What the job's shallow checkout of main looks like.
  const job = path.join(dir, "job")
  git(dir, "clone", "--quiet", "--depth=1", `file://${origin}`, job)

  const script = await step("Commit")
  const run = async (runSha: string, name: string) => {
    const output = path.join(dir, `${name}.out`)
    const summary = path.join(dir, `${name}.md`)
    await writeFile(output, "")
    await writeFile(summary, "")
    const result = await bash(
      script,
      { RUN_SHA: runSha, GITHUB_OUTPUT: output, GITHUB_STEP_SUMMARY: summary },
      job,
    )
    return {
      ...result,
      out: await readFile(output, "utf-8"),
      summary: await readFile(summary, "utf-8"),
    }
  }

  const current = await run(d, "current")
  expect(current.code).toBe(0)
  expect(current.out).toBe(`commit=${d}\n`)
  expect(current.summary).toContain(`Deploying main at \`${d}\``)
  expect(current.output).not.toContain("Deploy workflow changed")

  // Started for c; d changed only web/: deploys d with the same workflow, quietly.
  const sameWorkflow = await run(c, "same-workflow")
  expect(sameWorkflow.code).toBe(0)
  expect(sameWorkflow.out).toBe(`commit=${d}\n`)
  expect(sameWorkflow.summary).toContain(`This run started for \`${c}\``)
  expect(sameWorkflow.output).not.toContain("Deploy workflow changed")

  // Started for b, before c changed the workflow: its steps are older than
  // the source, so it refuses, records nothing to deploy, and says what to do.
  const older = await run(b, "older")
  expect(older.code).toBe(1)
  expect(older.out).toBe("")
  expect(older.output).toContain(
    `::error title=Deploy workflow changed::main's tip ${d} changed the deploy workflow since ${b}.`,
  )
  expect(older.output).toContain("Run workflow on main")
  expect(older.summary).toContain("Not deployed: the deploy workflow changed")
  expect(older.summary).not.toContain("Deploying main")

  // A change to the caller alone counts as drift too: e changes
  // web-deploy-main.yml, so a run started for d refuses at tip e.
  const e = await commit(CALLER, "v2\n")
  git(job, "fetch", "--quiet", "--depth=1", "origin", "main")
  git(job, "checkout", "--quiet", "--detach", "FETCH_HEAD")
  const callerOnly = await run(d, "caller-only")
  expect(callerOnly.code).toBe(1)
  expect(callerOnly.output).toContain(
    `::error title=Deploy workflow changed::main's tip ${e} changed the deploy workflow since ${d}.`,
  )
  expect(callerOnly.out).toBe("")

  // If the run's commit can't be fetched (say the repository went private),
  // the run fails with the recovery, not git's error alone.
  const unreachable = await run("f".repeat(40), "unreachable")
  expect(unreachable.code).toBe(1)
  expect(unreachable.output).toContain(
    `::error title=Can't check the deploy workflow::Couldn't fetch ${"f".repeat(40)} (is the repository still public?). Run workflow on main deploys the tip.`,
  )
  expect(unreachable.out).toBe("")
})
