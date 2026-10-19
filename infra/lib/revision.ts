import { Effect } from "effect"
import { execFile } from "node:child_process"
import { fileURLToPath } from "node:url"
import { promisify } from "node:util"

const run = promisify(execFile)
const root = fileURLToPath(new URL("../..", import.meta.url))

/**
 * The commit a deploy ships and where its code lives, so every span, log,
 * and issue says which change produced it.
 *
 * @remarks
 * A deploy from a working tree with uncommitted changes is marked `-dirty`:
 * its commit alone would not reproduce it. The repository URL is the
 * `origin` remote as an HTTPS address, so a commit id becomes a link.
 */
export const revision = Effect.fn("revision.read")(function* () {
  const git = (args: string[]) =>
    Effect.tryPromise({
      try: () => run("git", args, { cwd: root }),
      catch: () => new Error(`git ${args.join(" ")} failed.`),
    }).pipe(Effect.map(({ stdout }) => stdout.trim()))

  const commit = yield* git(["rev-parse", "HEAD"])
  const dirty = (yield* git(["status", "--porcelain"])) !== ""
  const remote = yield* git(["remote", "get-url", "origin"])

  return {
    commit,
    version: dirty ? `${commit}-dirty` : commit,
    repository: remote
      .replace(/^git@(?<host>[^:]+):/u, "https://$<host>/")
      .replace(/\.git$/u, ""),
  }
})
