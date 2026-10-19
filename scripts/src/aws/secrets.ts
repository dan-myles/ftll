#!/usr/bin/env bun
import {
  autocomplete,
  autocompleteMultiselect,
  cancel,
  confirm,
  intro,
  isCancel,
  log,
  multiline,
  note,
  outro,
  password,
  path as locate,
  select,
  spinner,
  text,
} from "@clack/prompts"
import { $ } from "bun"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { parseArgs, styleText } from "node:util"
import { z } from "zod"

/*
 * Interactive AWS Parameter Store CLI.
 *
 * `awsParam()` declares a SecureString parameter named after its variable,
 * under the schema's `namePrefix` path; `awsParam("NAME")` names it
 * explicitly. Every parameter under a declared prefix is listed, so values
 * whose declarations were removed show as undeclared and can be deleted.
 *
 * Values travel through stdin, never process arguments.
 */

const root = fileURLToPath(new URL("../../../", import.meta.url))
const varlock = path.join(root, "scripts/node_modules/varlock/bin/cli.js")
const pattern =
  /^(?<key>[A-Z][A-Z0-9_]*)\s*=\s*awsParam\(\s*(?:"(?<reference>[^"\n]+)")?\s*\)\s*(?:#.*)?$/gmu
const prefixed = /^# @initAws\(.*namePrefix="(?<prefix>[^"]*)".*\)$/mu

/** Each declared parameter name, and the schema that declares it first. */
type Declared = Map<string, string>
type Status = "set" | "missing" | "undeclared"

interface Entry {
  name: string
  source?: string
  value?: string
  status: Status
}

const prefixes = new Set<string>()
const stored = new Map<string, string>()
let changed = false

const aws = async (args: string[], input = "") => {
  const result = await $`aws ${args} --output json < ${new Response(input)}`
    .cwd(root)
    .nothrow()
    .quiet()

  return {
    code: result.exitCode,
    err: result.stderr.toString().trim(),
    out: result.stdout.toString(),
  }
}

const unwrap = (result: Awaited<ReturnType<typeof aws>>, label: string) => {
  if (result.code === 0) {
    return JSON.parse(result.out || "null") as unknown
  }

  throw new Error(result.err || `${label} failed`)
}

const busy = async <T>(
  start: string,
  done: string,
  task: () => Promise<T>,
): Promise<T> => {
  const spin = spinner()
  spin.start(start)

  const result = await task().catch((error: unknown) => {
    spin.error(`${start} failed`)
    throw error
  })

  spin.stop(done)
  return result
}

const discover = async () => {
  const patterns = ["*.env.schema"]
  const listing =
    await $`git ls-files --cached --others --exclude-standard --deduplicate -- ${patterns}`
      .cwd(root)
      .text()
  const files = listing.split("\n").filter(Boolean)
  const declared: Declared = new Map()

  // Several workspaces often declare the value they read. One stored value is
  // one entry; the first declaration is reported as its source.
  for (const file of files) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- Files are read in order so the first declaration wins and errors surface per file.
    if (!(await Bun.file(path.join(root, file)).exists())) {
      continue
    }
    // oxlint-disable-next-line eslint/no-await-in-loop -- Files are read in order so the first declaration wins and errors surface per file.
    const source = await Bun.file(path.join(root, file)).text()
    const references = [...source.matchAll(pattern)]
    if (references.length === 0) {
      continue
    }

    // Listing by path finds parameters whose declarations were removed, so
    // every schema keeps its parameters under a path.
    const prefix = prefixed.exec(source)?.groups?.prefix ?? ""
    if (!/^\/(?:[\w.-]+\/)+$/u.test(prefix)) {
      throw new Error(`${file}: @initAws needs a namePrefix path like "/app/"`)
    }
    prefixes.add(prefix)

    for (const [, key, reference] of references) {
      const name = `${prefix}${reference ?? key}`
      if (!declared.has(name)) {
        declared.set(name, file)
      }
    }
  }

  return { declared, files }
}

const load = async (): Promise<void> => {
  const listed = await Promise.all(
    [...prefixes].map(async (prefix) =>
      z
        .array(z.tuple([z.string(), z.string()]))
        .parse(
          unwrap(
            await aws([
              "ssm",
              "get-parameters-by-path",
              "--path",
              prefix,
              "--recursive",
              "--with-decryption",
              "--query",
              "Parameters[].[Name,Value]",
            ]),
            `List ${prefix}`,
          ),
        ),
    ),
  )

  stored.clear()
  for (const [name, value] of listed.flat()) {
    stored.set(name, value)
  }
}

const write = async (name: string, value: string): Promise<void> => {
  unwrap(
    await aws(
      [
        "ssm",
        "put-parameter",
        "--name",
        name,
        "--type",
        "SecureString",
        "--overwrite",
        "--value",
        "file:///dev/stdin",
      ],
      value,
    ),
    `Write ${name}`,
  )
  stored.set(name, value)
  changed = true
}

const entries = (declared: Declared): Entry[] =>
  // oxlint-disable-next-line unicorn/no-array-sort -- The configured TypeScript lib predates toSorted; this sorts a fresh copy.
  [...new Set([...declared.keys(), ...stored.keys()])].sort().map((name) => {
    const source = declared.get(name)
    const value = stored.get(name)
    const filled = value?.trim() ? "set" : "missing"
    const status: Status = source ? filled : "undeclared"

    return { name, source, status, value }
  })

const hint = (entry: Entry): string => {
  if (entry.status === "set") {
    return styleText("green", `set · ${entry.value?.length} chars`)
  }
  if (entry.status === "missing") {
    return styleText("yellow", "missing")
  }

  return styleText("dim", "undeclared")
}

const ask = async (label: string, skippable: boolean) => {
  const method = await select({
    initialValue: /PRIVATE_KEY|CERT|PEM/u.test(label) ? "file" : "hidden",
    message: `Enter ${label}`,
    options: [
      { hint: "hidden input", label: "Type or paste", value: "hidden" },
      {
        hint: "visible · Enter twice to submit",
        label: "Multi-line",
        value: "multiline",
      },
      { label: "Read from a file", value: "file" },
      ...(skippable ? [{ label: "Skip for now", value: "skip" }] : []),
    ],
  })

  if (isCancel(method)) {
    return method
  }
  if (method === "skip") {
    return ""
  }
  if (method === "hidden") {
    return password({ message: label })
  }
  if (method === "multiline") {
    return multiline({ message: label })
  }

  const file = await locate({ message: `File for ${label}`, root })
  if (isCancel(file)) {
    return file
  }

  return Bun.file(file).text()
}

const fill = async (declared: Declared): Promise<void> => {
  const missing = entries(declared).filter(
    (entry) => entry.status === "missing",
  )

  for (const [index, entry] of missing.entries()) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- Interactive prompts run one at a time.
    const value = await ask(
      `${entry.name} (${index + 1}/${missing.length})`,
      true,
    )

    if (isCancel(value)) {
      return
    }
    if (!value.trim()) {
      log.info(`Skipped ${entry.name}`)
      continue
    }

    // oxlint-disable-next-line eslint/no-await-in-loop -- Each value is saved before the next prompt.
    await busy(`Saving ${entry.name}`, `Saved ${entry.name}`, () =>
      write(entry.name, value),
    )
  }
}

const purge = (name: string): Promise<void> =>
  busy(`Deleting ${name}`, `Deleted ${name}`, async () => {
    unwrap(
      await aws(["ssm", "delete-parameter", "--name", name]),
      `Delete ${name}`,
    )
    stored.delete(name)
    changed = true
  })

const erase = async (targets: Entry[]): Promise<void> => {
  const live = targets.filter((entry) => entry.source)

  if (live.length > 0) {
    log.warn(
      [
        "Still declared; anything that resolves these will fail:",
        ...live.map((entry) => `${entry.name}  ← ${entry.source}`),
      ].join("\n"),
    )
  }

  const accepted = await confirm({
    initialValue: false,
    message: `Delete ${targets.length} selected parameters? Parameter Store deletes immediately, with no recovery.`,
  })
  if (accepted !== true) {
    return
  }

  for (const { name } of targets) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- Parameters are deleted one at a time, in order, with a spinner each.
    await purge(name)
  }
}

const manage = async (declared: Declared, entry: Entry): Promise<void> => {
  let current = entry

  for (;;) {
    const { name } = current
    // oxlint-disable-next-line eslint/no-await-in-loop -- Interactive menu loop; each prompt waits on the last action.
    const action = await select({
      message: `${name} · ${hint(current)}`,
      options: [
        {
          label: current.value === undefined ? "Set value" : "Update value",
          value: "set",
        },
        {
          disabled: current.value === undefined,
          label: "Reveal value",
          value: "reveal",
        },
        {
          disabled: current.value === undefined,
          hint: current.source ? `declared in ${current.source}` : undefined,
          label: "Delete parameter",
          value: "delete",
        },
        { label: "Back", value: "back" },
      ],
    })

    if (isCancel(action) || action === "back") {
      return
    }

    if (action === "reveal") {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Interactive menu loop; each prompt waits on the last action.
      const accepted = await confirm({
        initialValue: false,
        message: `Print ${name} to the terminal?`,
      })
      if (accepted === true && current.value !== undefined) {
        note(current.value, name)
      }
    }

    if (action === "set") {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Interactive menu loop; each prompt waits on the last action.
      const value = await ask(name, false)

      if (isCancel(value)) {
        continue
      }
      if (!value.trim()) {
        log.warn("Empty value; nothing saved")
        continue
      }

      // oxlint-disable-next-line eslint/no-await-in-loop -- The value is saved before the menu is shown again.
      await busy(`Saving ${name}`, `Saved ${name}`, () => write(name, value))
    }

    if (action === "delete") {
      // oxlint-disable-next-line eslint/no-await-in-loop -- The delete finishes before the menu is shown again.
      await erase([current])
    }

    const next = entries(declared).find((item) => item.name === name)
    if (!next) {
      return
    }

    current = next
  }
}

const browse = async (declared: Declared): Promise<void> => {
  const picked = await autocomplete({
    maxItems: 12,
    message: "Search parameters",
    options: entries(declared).map((entry) => ({
      hint: hint(entry),
      label: entry.name,
      value: entry,
    })),
  })
  if (isCancel(picked)) {
    return
  }

  await manage(declared, picked)
}

const create = async (declared: Declared): Promise<void> => {
  const prefix =
    prefixes.size === 1
      ? [...prefixes][0]
      : await select({
          message: "Choose a path",
          options: [...prefixes].map((value) => ({ label: value, value })),
        })
  if (prefix === undefined || isCancel(prefix)) {
    return
  }

  const key = await text({
    message: "Variable name",
    placeholder: "EXAMPLE_API_KEY",
    validate: (value) => {
      if (!/^[A-Z][A-Z0-9_]*$/u.test(value ?? "")) {
        return "Use UPPER_SNAKE_CASE"
      }
      if (stored.has(`${prefix}${value}`)) {
        return "Parameter exists; update it from Browse"
      }
    },
  })
  if (isCancel(key)) {
    return
  }

  const name = `${prefix}${key}`
  const value = await ask(name, false)

  if (isCancel(value)) {
    return
  }
  if (!value.trim()) {
    log.warn("Empty value; nothing saved")
    return
  }

  await busy(`Saving ${name}`, `Saved ${name}`, () => write(name, value))

  if (declared.has(name)) {
    return
  }
  note(`${key}=awsParam()`, "Declare it where it is read")
}

const remove = async (declared: Declared): Promise<void> => {
  const picked = await autocompleteMultiselect({
    message: "Select parameters to delete",
    options: entries(declared)
      .filter((entry) => entry.value !== undefined)
      .map((entry) => ({
        hint: hint(entry),
        label: entry.name,
        value: entry,
      })),
  })
  if (isCancel(picked) || picked.length === 0) {
    return
  }

  await erase(picked)
}

const verify = async (files: string[]): Promise<boolean> => {
  const sources = await Promise.all(
    files.map(async (file) =>
      (await Bun.file(path.join(root, file)).exists())
        ? Bun.file(path.join(root, file)).text()
        : "",
    ),
  )
  const keys = [
    ...new Set(
      sources.flatMap((source) =>
        [...source.matchAll(pattern)].flatMap(([, key]) => (key ? [key] : [])),
      ),
    ),
  ]
  let valid = true

  for (const file of files.filter((item) => item.endsWith(".env.schema"))) {
    // Runtime schemas validate injected values; only schemas that initialize
    // the AWS plugin resolve stored parameters directly.
    // oxlint-disable-next-line eslint/no-await-in-loop -- Schemas validate one at a time so Varlock runs and errors stay in file order.
    const source = await Bun.file(path.join(root, file)).text()
    if (!source.includes("# @initAws(")) {
      continue
    }

    const result =
      // oxlint-disable-next-line eslint/no-await-in-loop -- Schemas validate one at a time so Varlock runs and errors stay in file order.
      await $`bun ${varlock} load --path ${path.join(root, file)} --filter ${keys.join(",")} --agent`
        .cwd(root)
        .nothrow()
        .quiet()
    if (result.exitCode === 0) {
      continue
    }

    valid = false
    log.error(
      `${file} failed validation:\n${(result.stderr.toString() || result.stdout.toString()).trim()}`,
    )
  }

  return valid
}

const main = async (): Promise<void> => {
  const { values: flags } = parseArgs({
    args: process.argv.slice(2),
    options: { profile: { type: "string" } },
  })
  if (flags.profile) {
    process.env.AWS_PROFILE = flags.profile
  }
  if (!process.stdin.isTTY) {
    throw new Error("The secrets CLI needs an interactive terminal")
  }

  intro(styleText("inverse", " FTLL secrets "))

  const { files, declared } = await discover()
  if (declared.size === 0) {
    throw new Error("No awsParam() declarations found")
  }

  const account = await busy(
    "Checking AWS identity",
    "AWS identity found",
    async () =>
      z
        .string()
        .regex(/^\d{12}$/u)
        .parse(
          unwrap(
            await aws(["sts", "get-caller-identity", "--query", "Account"]),
            "AWS account lookup",
          ),
        ),
  )

  note(
    [
      `Profile  ${process.env.AWS_PROFILE ?? "default credential chain"}`,
      `Account  ${account}`,
      `Region   ${process.env.AWS_REGION}`,
    ].join("\n"),
    "Target",
  )

  const accepted = await confirm({
    initialValue: false,
    message: `Manage parameters in AWS account ${account}?`,
  })
  if (accepted !== true) {
    cancel("Cancelled")
    return
  }

  await busy("Loading parameters", `Loaded parameters from ${account}`, load)

  const flows = {
    browse,
    create,
    fill,
    reload: () => busy("Reloading parameters", "Parameters reloaded", load),
    remove,
  }

  for (;;) {
    const all = entries(declared)
    const count = (status: Status) =>
      all.filter((entry) => entry.status === status).length
    const missing = count("missing")

    // oxlint-disable-next-line eslint/no-await-in-loop -- Interactive menu loop; each prompt waits on the last action.
    const action = await select<keyof typeof flows | "exit">({
      initialValue: missing > 0 ? "fill" : "browse",
      message: `${account} · ${count("set")} set · ${missing} missing · ${count("undeclared")} undeclared`,
      options: [
        {
          disabled: missing === 0,
          hint: `${missing} missing`,
          label: "Fill missing values",
          value: "fill",
        },
        { label: "Browse and edit", value: "browse" },
        { label: "Add a parameter", value: "create" },
        { label: "Delete parameters", value: "remove" },
        { label: "Reload from AWS", value: "reload" },
        { label: "Exit", value: "exit" },
      ],
    })

    if (isCancel(action) || action === "exit") {
      break
    }

    // A failed AWS call ends the current action, not the session. The store
    // only changes after a successful write, so the menu stays accurate.
    // oxlint-disable-next-line eslint/no-await-in-loop -- Interactive menu loop; the action finishes before the menu is shown again.
    await flows[action](declared).catch((error: unknown) => {
      log.error(error instanceof Error ? error.message : String(error))
    })
  }

  if (!changed) {
    outro("No changes")
    return
  }

  const valid = await busy(
    "Validating with Varlock",
    "Validation finished",
    () => verify(files),
  )
  if (!valid) {
    process.exitCode = 1
  }

  outro(
    valid
      ? "Parameters saved and validated"
      : "Parameters saved; fix the errors above",
  )
}

await main().catch((error: unknown) => {
  log.error(error instanceof Error ? error.message : "Secrets CLI failed")
  process.exitCode = 1
})
