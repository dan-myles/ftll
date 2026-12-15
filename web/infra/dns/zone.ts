import { Effect, Schema } from "effect"
import { mkdir, readFile, writeFile } from "node:fs/promises"
import { homedir } from "node:os"
import path from "node:path"

import { APEX } from "#infra/lib/config.ts"
import {
  call,
  checkAnswer,
  listRecords,
  MANAGED,
  ZoneRecord,
  ZoneError,
} from "#infra/lib/zone.ts"

/*
 * The cutover's manual steps, one record at a time (docs/web/DEPLOY.md):
 *
 *   bun run dns:export                      read-only; saves the whole zone
 *   bun run dns:release <export> <id>       deletes one apex/www address record
 *   bun run dns:restore <export> <id>       puts it back, from the export
 *
 * Exports go to ~/.ftll-coord/dns/, outside the repository. `release` and
 * `restore` act only on an A, AAAA or CNAME at ftll.io or www.ftll.io that
 * the named export holds, so nothing else in the zone can be changed here.
 */

const DIR = path.join(homedir(), ".ftll-coord", "dns")
const ADDRESS = new Set(["A", "AAAA", "CNAME"])

const Export = Schema.Struct({
  zone: Schema.String,
  exportedAt: Schema.String,
  records: Schema.Array(ZoneRecord),
})

const fail = (message: string) => Effect.fail(new ZoneError({ message }))

const line = (record: ZoneRecord) =>
  `${record.id}  ${record.type.padEnd(5)} ${record.name} -> ${record.content}  ttl=${record.ttl}${record.proxied === true ? " proxied" : ""}`

const exportZone = Effect.gen(function* () {
  const records = yield* listRecords()
  const exportedAt = new Date().toISOString()
  const file = path.join(DIR, `${APEX}-${exportedAt.replaceAll(":", "")}.json`)
  yield* Effect.tryPromise({
    try: async () => {
      await mkdir(DIR, { recursive: true, mode: 0o700 })
      await writeFile(
        file,
        `${JSON.stringify({ zone: APEX, exportedAt, records }, null, 2)}\n`,
        { flag: "wx", mode: 0o600 },
      )
    },
    catch: () => new ZoneError({ message: `Could not write ${file}.` }),
  })
  console.log(`Saved ${records.length} records to ${file}`)
  for (const record of records) {
    console.log(line(record))
  }
})

const readExport = Effect.fn("dns.readExport")(function* (file: string) {
  const text = yield* Effect.tryPromise({
    try: async () => await readFile(file, "utf-8"),
    catch: () => new ZoneError({ message: `Could not read ${file}.` }),
  })
  return yield* Schema.decodeUnknownEffect(Schema.fromJsonString(Export))(text)
})

/** The record `id` from the export, if it is one this script may act on. */
const pick = Effect.fn("dns.pick")(function* (file: string, id: string) {
  const saved = yield* readExport(file)
  const record = saved.records.find((candidate) => candidate.id === id)
  if (!record) {
    return yield* fail(`${id} isn't in ${file}.`)
  }
  if (
    !MANAGED.some((name) => name === record.name) ||
    !ADDRESS.has(record.type)
  ) {
    return yield* fail(
      `Only A, AAAA and CNAME records at ${MANAGED.join(" or ")} can move.`,
    )
  }
  return record
})

const release = Effect.fn("dns.release")(function* (file: string, id: string) {
  const record = yield* pick(file, id)
  const live = (yield* listRecords()).find((candidate) => candidate.id === id)
  if (!live) {
    return yield* fail(`${id} is no longer in the zone; nothing to release.`)
  }
  if (
    live.type !== record.type ||
    live.name !== record.name ||
    live.content !== record.content
  ) {
    return yield* fail(`${id} changed since ${file}; export again first.`)
  }
  yield* checkAnswer(
    yield* call(`/dns_records/${encodeURIComponent(id)}`, { method: "DELETE" }),
  )
  console.log(`Released ${line(record)}`)
  return record
})

const restore = Effect.fn("dns.restore")(function* (file: string, id: string) {
  const record = yield* pick(file, id)
  const live = yield* listRecords()
  if (live.some((candidate) => candidate.id === id)) {
    return yield* fail(`${id} is still in the zone; nothing to restore.`)
  }
  const clash = live.filter(
    (candidate) =>
      candidate.name === record.name && ADDRESS.has(candidate.type),
  )
  if (clash.length > 0) {
    return yield* fail(
      `${record.name} has address records now; run domain:destroy first:\n${clash.map(line).join("\n")}`,
    )
  }
  yield* checkAnswer(
    yield* call("/dns_records", {
      method: "POST",
      body: JSON.stringify({
        name: record.name,
        type: record.type,
        content: record.content,
        ttl: record.ttl,
        proxied: record.proxied ?? false,
        ...(record.comment !== undefined &&
          record.comment !== null && { comment: record.comment }),
      }),
    }),
  )
  console.log(`Restored ${line(record)}`)
  return record
})

const [command, file, id] = process.argv.slice(2)
const program = Effect.gen(function* () {
  if (command === "export") {
    return yield* exportZone
  }
  if (
    (command === "release" || command === "restore") &&
    file !== undefined &&
    id !== undefined
  ) {
    return yield* command === "release" ? release(file, id) : restore(file, id)
  }
  return yield* fail(
    "Usage: zone.ts export | release <export.json> <id> | restore <export.json> <id>",
  )
})

try {
  await Effect.runPromise(program)
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error))
  process.exitCode = 1
}
