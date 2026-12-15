import { afterAll, beforeAll, expect, test } from "bun:test"
import { rm } from "node:fs/promises"
import path from "node:path"

/*
 * The site stack against a stand-in for Vercel's API, run through Alchemy's
 * real CLI: a project that already exists under the stage's name is left
 * alone (no write reaches Vercel), and a missing one is planned as a create.
 * No credentials, no network beyond localhost.
 */

const infra = path.join(import.meta.dir, "..")
const STAGE = `test-${process.pid}`
const LIMIT_MS = 60_000

interface Call {
  method: string
  path: string
}

let existing = true
const calls: Call[] = []
const vercel = Bun.serve({
  port: 0,
  fetch(request) {
    const url = new URL(request.url)
    calls.push({ method: request.method, path: url.pathname })
    const project = /^\/v9\/projects\/(?<name>[^/]+)$/u.exec(url.pathname)
    if (request.method === "GET" && project?.groups && existing) {
      return Response.json({
        id: "prj_someone_else",
        name: decodeURIComponent(project.groups.name ?? ""),
        accountId: "acct_personal",
      })
    }
    return Response.json({ error: { code: "not_found" } }, { status: 404 })
  },
})

const alchemy = async (...args: string[]) => {
  const child = Bun.spawn(
    [
      "bun",
      "x",
      "alchemy",
      ...args,
      "--config",
      "site/index.ts",
      "--stage",
      STAGE,
    ],
    {
      cwd: infra,
      env: {
        ...process.env,
        ALCHEMY_TELEMETRY_DISABLED: "1",
        CI: "true",
        VERCEL_API_URL: vercel.url.origin,
        VERCEL_TOKEN: "test-token",
      },
      stdout: "pipe",
      stderr: "pipe",
      timeout: LIMIT_MS,
    },
  )
  const [stdout, stderr, code] = await Promise.all([
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
    child.exited,
  ])
  return { code, output: `${stdout}\n${stderr}` }
}

const writes = () => calls.filter((call) => call.method !== "GET")

const clean = async () => {
  await rm(path.join(infra, ".alchemy", "state", "ftll-site", STAGE), {
    recursive: true,
    force: true,
  })
}

beforeAll(clean)
afterAll(async () => {
  await vercel.stop(true)
  await clean()
})

test(
  "a project the stage didn't create is never taken over",
  async () => {
    existing = true
    calls.length = 0
    const { code, output } = await alchemy("deploy", "--yes")
    expect(code).not.toBe(0)
    expect(output).toContain("OwnedBySomeoneElse")
    expect(writes()).toEqual([])
    expect(output).not.toContain("test-token")
  },
  LIMIT_MS,
)

test(
  "a missing project is planned as a create, without writing",
  async () => {
    existing = false
    calls.length = 0
    const { code, output } = await alchemy("plan")
    expect(code).toBe(0)
    expect(output).toContain("Plan: 1 to create")
    expect(output).toContain("[Site] create")
    expect(output).toContain("[Vercel.Deploy] run")
    expect(writes()).toEqual([])
  },
  LIMIT_MS,
)
