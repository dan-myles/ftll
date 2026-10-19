#!/usr/bin/env bun
import {
  cancel,
  confirm,
  intro,
  isCancel,
  log,
  note,
  outro,
  spinner,
  text,
} from "@clack/prompts"
import { $ } from "bun"
import { existsSync } from "node:fs"
import {
  lstat,
  mkdir,
  readFile,
  rename,
  rmdir,
  writeFile,
} from "node:fs/promises"
import path from "node:path"

/*
 * Template identity replacement.
 *
 * Rewrites every tracked text file and path from one identity to another: the
 * lowercase identifier (`acme`, also matched upper-cased) and the display name
 * (`Acme`). The lockfile only has its workspace scopes rewritten so resolved
 * dependencies stay locked. Generated environment modules are skipped and
 * regenerated afterwards, then the repository is reinstalled, formatted, and
 * audited for anything the old identity left behind.
 */

interface Identity {
  oldId: string
  newId: string
  oldName: string
  newName: string
}

interface Tracked {
  mode: string
  path: string
}

interface Move {
  from: string
  to: string
}

const self = "scripts/src/replace.ts"
const generated = new Set([
  "apps/native/src/env.generated.ts",
  "apps/web/src/env.generated.d.ts",
  "infra/env.generated.ts",
])

const tracked = async (root: string): Promise<Tracked[]> => {
  const output = await $`git ls-files --stage -z`.cwd(root).text()

  return output
    .split("\0")
    .filter(Boolean)
    .map((record) => {
      const tab = record.indexOf("\t")

      return {
        mode: record.slice(0, record.indexOf(" ")),
        path: record.slice(tab + 1),
      }
    })
}

const mapping = (identity: Identity, file?: string): Map<string, string> => {
  if (file === "bun.lock") {
    return new Map([[`@${identity.oldId}/`, `@${identity.newId}/`]])
  }

  return new Map([
    [identity.oldId, identity.newId],
    [identity.oldId.toUpperCase(), identity.newId.toUpperCase()],
    [identity.oldName, identity.newName],
  ])
}

const replace = (value: string, values: Map<string, string>) => {
  const keys = [...values.keys()]
  // oxlint-disable-next-line unicorn/no-array-sort -- The configured TypeScript lib predates toSorted; this sorts a fresh copy.
  keys.sort((left, right) => right.length - left.length)
  const tokens = keys.map((token) =>
    token.replaceAll(/[.*+?^${}()|[\]\\]/gu, String.raw`\$&`),
  )
  let matches = 0
  const next = value.replaceAll(new RegExp(tokens.join("|"), "gu"), (token) => {
    matches += 1

    return values.get(token) ?? token
  })

  return { matches, value: next }
}

const scan = async (
  root: string,
  files: Tracked[],
  identity: Identity,
  options: { includeGenerated?: boolean; write?: boolean } = {},
) => {
  const results = await Promise.all(
    files
      .filter((file) => file.mode !== "160000" && file.path !== self)
      .filter((file) => options.includeGenerated || !generated.has(file.path))
      .map(async (file) => {
        const target = path.resolve(root, file.path)
        const stats = await lstat(target)

        if (!stats.isFile()) {
          return { file: file.path, matches: 0 }
        }

        const bytes = await readFile(target)

        if (bytes.includes(0)) {
          return { file: file.path, matches: 0 }
        }

        const result = replace(
          bytes.toString("utf-8"),
          mapping(identity, file.path),
        )

        if (options.write && result.matches > 0) {
          await writeFile(target, result.value, "utf-8")
        }

        return { file: file.path, matches: result.matches }
      }),
  )
  const changed = results.filter((result) => result.matches > 0)

  return {
    files: changed.map((result) => result.file),
    matches: changed.reduce((total, result) => total + result.matches, 0),
  }
}

const plan = (root: string, files: Tracked[], identity: Identity): Move[] => {
  const moves = files
    .filter((file) => file.mode !== "160000")
    .map((file) => ({
      from: file.path,
      to: replace(file.path, mapping(identity)).value,
    }))
    .filter((move) => move.from !== move.to)
  const targets = new Set(moves.map((move) => move.to))

  if (targets.size !== moves.length) {
    throw new Error("Multiple tracked paths would be renamed to the same path")
  }

  const taken = moves.find((move) => existsSync(path.resolve(root, move.to)))

  if (taken) {
    throw new Error(`Cannot rename ${taken.from}: ${taken.to} already exists`)
  }

  return moves
}

const move = async (root: string, moves: Move[]) => {
  await Promise.all(
    moves.map(async (entry) => {
      const to = path.resolve(root, entry.to)

      await mkdir(path.dirname(to), { recursive: true })
      await rename(path.resolve(root, entry.from), to)
    }),
  )

  // Remove the directories the moves emptied, deepest first; non-empty ones stay.
  const directories = new Set(
    moves.flatMap((entry) => {
      const parents: string[] = []

      for (
        let directory = path.dirname(entry.from);
        directory !== ".";
        directory = path.dirname(directory)
      ) {
        parents.push(directory)
      }

      return parents
    }),
  )

  // oxlint-disable-next-line unicorn/no-array-sort -- The configured TypeScript lib predates toSorted; this sorts a fresh copy.
  const deepest = [...directories].sort(
    (left, right) => right.length - left.length,
  )

  for (const directory of deepest) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- A parent is only empty once its children are gone.
    await rmdir(path.resolve(root, directory)).catch(() => null)
  }
}

const prompt = async (message: string, placeholder: string) => {
  const value = await text({
    message,
    placeholder,
    validate: (input) => (input?.trim() ? undefined : "Enter a value"),
  })

  if (isCancel(value)) {
    cancel("Replacement cancelled")
    process.exit(0)
  }

  return value.trim()
}

intro("Template identity replacement")

const top = await $`git rev-parse --show-toplevel`.text()
const root = top.trim()

if (path.resolve(process.cwd()) !== path.resolve(root)) {
  throw new Error("Run this command from the repository root")
}

const oldId = await prompt("Current lowercase identifier", "acme")
const newId = await prompt("New lowercase identifier", "mycompany")
const oldName = await prompt("Current display name", "Acme")
const newName = await prompt("New display name", "My Company")
const identity = { newId, newName, oldId, oldName }
const id = /^[a-z][a-z0-9-]*$/u

if (!id.test(identity.oldId) || !id.test(identity.newId)) {
  throw new Error(
    "Identifiers must use lowercase letters, numbers, and hyphens",
  )
}

if (
  identity.oldId === identity.newId ||
  identity.oldName === identity.newName
) {
  throw new Error("Old and new identities must differ")
}

const files = await tracked(root)
const submodules = files.filter((file) => file.mode === "160000").length
const preview = await scan(root, files, identity)
const moves = plan(root, files, identity)

if (preview.matches === 0 && moves.length === 0) {
  throw new Error("No identity matches found; check the current values")
}

note(
  [
    `${identity.oldName} / ${identity.oldId} → ${identity.newName} / ${identity.newId}`,
    `${preview.matches} tracked text match(es)`,
    `${moves.length} tracked path rename(s)`,
    `${submodules} submodule(s) skipped`,
    "Generated output and isolated dependencies will be refreshed.",
  ].join("\n"),
  "Planned replacement",
)

const proceed = await confirm({
  initialValue: false,
  message: "Replace this repository identity?",
})

if (isCancel(proceed) || !proceed) {
  cancel("Replacement cancelled")
  process.exit(0)
}

const progress = spinner()
progress.start("Updating tracked files")
const changed = await scan(root, files, identity, { write: true })
await move(root, moves)
progress.stop(
  `Updated ${changed.files.length} files and renamed ${moves.length} paths`,
)

log.info("Cleaning stale generated output and dependencies")
await $`task clean`.cwd(root)

log.info("Installing isolated dependencies without changing locked versions")
await $`task install FROZEN=true`.cwd(root)

log.info("Regenerating typed environment modules")
await $`task env:generate`.cwd(root)

log.info("Formatting files and normalizing workspace manifests")
await $`task ck:fix`.cwd(root)

const after = await tracked(root)
const audit = await scan(root, after, identity, { includeGenerated: true })
const stale = after
  .filter((file) => file.mode !== "160000")
  .filter((file) => replace(file.path, mapping(identity)).matches > 0)
  .map((file) => file.path)

if (audit.matches > 0 || stale.length > 0) {
  throw new Error(
    `Old identity remains in: ${[...new Set([...audit.files, ...stale])].join(", ")}`,
  )
}

note(
  [
    `${changed.matches} text replacement(s) across ${changed.files.length} file(s)`,
    `${moves.length} tracked path rename(s)`,
    `${submodules} submodule(s) skipped`,
  ].join("\n"),
  "Summary",
)
outro("Template identity updated. Review the Git diff before committing.")
