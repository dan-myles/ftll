import type { Settings } from "#desktop/main/imap.ts"
import type { Account, Input, Message, Thread } from "#desktop/shared/ipc.ts"
/*
 * The local mail store: one SQLite database in the app's data folder, through
 * the SQLite built into Electron's Node.js. Every screen reads from here, never
 * from the network, so the inbox opens instantly and works offline.
 *
 * Messages are the source of truth: each row is one message, where it lives
 * on the server (folder and UID), and its flags. Threads are derived from
 * their messages by `refresh` and stored only so the inbox can be listed
 * cheaply. A message is identified by its Message-ID, so a copy in Sent and
 * one in the inbox are the same row.
 *
 * A person's change writes here first and queues itself in `outbox`, which
 * sync sends to the server. While a thread has queued changes, sync leaves
 * its messages alone, so a change never flickers back before the server has
 * it.
 */
import type { SQLOutputValue } from "node:sqlite"

import { app } from "electron"
import path from "node:path"
import { DatabaseSync } from "node:sqlite"

/** The store's layout; a database from an older layout is started over. */
const version = 2

const schema = `
pragma journal_mode = wal;
create table if not exists account (
  id integer primary key check (id = 1),
  email text not null,
  kind text not null,
  settings text
);
create table if not exists folders (
  path text primary key,
  validity text not null,
  next integer not null,
  modseq text
);
create table if not exists messages (
  id text primary key,
  thread text not null,
  folder text,
  uid integer,
  seen integer not null,
  flagged integer not null,
  important integer not null,
  labels text not null,
  mine integer not null,
  name text not null,
  address text not null,
  recipients text not null,
  at text not null,
  subject text not null,
  body text not null,
  markup text not null,
  header text,
  refs text not null
);
create index if not exists messages_thread on messages (thread, at);
create index if not exists messages_place on messages (folder, uid);
create index if not exists messages_header on messages (header);
create table if not exists threads (
  id text primary key,
  subject text not null,
  name text not null,
  address text not null,
  label text,
  important integer not null,
  inbox integer not null,
  unread integer not null,
  starred integer not null,
  at text not null,
  snippet text not null,
  count integer not null
);
create index if not exists threads_inbox on threads (inbox, at desc);
create table if not exists outbox (
  id integer primary key autoincrement,
  thread text not null,
  change text not null,
  attempts integer not null default 0
);
`

/** A message as sync or the sample writes it. */
export interface Incoming {
  id: string
  thread: string
  folder: string | null
  uid: number | null
  seen: boolean
  flagged: boolean
  important: boolean
  labels: string[]
  mine: boolean
  from: { name: string; email: string }
  to: { name: string; email: string }[]
  at: string
  subject: string
  text: string
  html: string
  header?: string
  refs: string[]
}

/** A stored message, with where it lives and the headers a reply needs. */
export interface Stored extends Message {
  folder: string | null
  uid: number | null
  mine: boolean
  header?: string
  refs: string[]
}

/** A person's change waiting to reach the server. */
export interface Queued {
  id: number
  change: Input<"threads.update">
  attempts: number
}

let database: DatabaseSync | undefined

/** The open database, created, or started over from an older layout, on first use. */
function db() {
  if (!database) {
    database = new DatabaseSync(path.join(app.getPath("userData"), "mail.db"))
    const current = Number(
      database.prepare("pragma user_version").get()?.["user_version"] ?? 0,
    )
    if (current !== version) {
      database.exec(
        "drop table if exists outbox; drop table if exists messages; drop table if exists threads; drop table if exists folders; drop table if exists account;",
      )
    }
    database.exec(schema)
    database.exec(`pragma user_version = ${version}`)
  }
  return database
}

/** Runs `work` in one transaction, so readers never see half of it. */
function transaction(work: () => void) {
  db().exec("begin")
  try {
    work()
    db().exec("commit")
  } catch (error) {
    db().exec("rollback")
    throw error
  }
}

/** A database text column, which may be null. */
function text(value: SQLOutputValue | undefined) {
  return typeof value === "string" ? value : undefined
}

/** The account whose mail is stored, with how to reach it. */
export function account() {
  const row = db().prepare("select * from account").get()
  if (!row) {
    return null
  }
  const settings = text(row["settings"])
  return {
    email: String(row["email"]),
    kind: String(row["kind"]) === "imap" ? "imap" : "sample",
    settings: settings ? (JSON.parse(settings) as Settings) : undefined,
  } satisfies Account & { settings?: Settings }
}

/** Starts the store over for a new account, or for none, dropping everything stored. */
export function reset(next: Account | null, settings?: Settings) {
  transaction(() => {
    db().exec(
      "delete from outbox; delete from messages; delete from threads; delete from folders; delete from account",
    )
    if (next) {
      db()
        .prepare(
          "insert into account (id, email, kind, settings) values (1, ?, ?, ?)",
        )
        .run(next.email, next.kind, settings ? JSON.stringify(settings) : null)
    }
  })
}

/** What sync last saw of a folder: its UIDVALIDITY, next UID, and HIGHESTMODSEQ. */
export function folder(place: string) {
  const row = db().prepare("select * from folders where path = ?").get(place)
  if (!row) {
    return
  }
  return {
    validity: String(row["validity"]),
    next: Number(row["next"]),
    modseq: text(row["modseq"]),
  }
}

/** Records what sync saw of a folder. */
export function saw(
  place: string,
  state: { validity: string; next: number; modseq?: string },
) {
  db()
    .prepare(
      `insert into folders (path, validity, next, modseq) values (?, ?, ?, ?)
       on conflict (path) do update set validity = excluded.validity, next = excluded.next, modseq = excluded.modseq`,
    )
    .run(place, state.validity, state.next, state.modseq ?? null)
}

/** Whether a thread has changes still waiting to reach the server. */
export function waiting(thread: string) {
  return Boolean(
    db().prepare("select 1 from outbox where thread = ?").get(thread),
  )
}

/** The thread of a stored message this one replies to, or that replies to it. */
export function related(header: string | undefined, refs: string[]) {
  if (refs.length > 0) {
    const marks = refs.map(() => "?").join(", ")
    const row = db()
      .prepare(`select thread from messages where header in (${marks}) limit 1`)
      .get(...refs)
    if (row) {
      return String(row["thread"])
    }
  }
  if (header) {
    const row = db()
      .prepare("select thread from messages where instr(refs, ?) > 0 limit 1")
      .get(header)
    if (row) {
      return String(row["thread"])
    }
  }
}

/** Whether a message is stored, by its id. */
export function has(id: string) {
  return Boolean(db().prepare("select 1 from messages where id = ?").get(id))
}

/**
 * Stores a message, or updates where it lives and its flags. A message
 * already in the inbox keeps that place when its copy in Sent is seen, and a
 * thread with queued changes is left as it is. Returns the message's thread.
 */
export function upsert(incoming: Incoming) {
  const existing = db()
    .prepare("select thread, folder from messages where id = ?")
    .get(incoming.id)
  if (!existing) {
    db()
      .prepare(
        `insert into messages (id, thread, folder, uid, seen, flagged, important, labels, mine, name, address, recipients, at, subject, body, markup, header, refs)
         values (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
      )
      .run(
        incoming.id,
        incoming.thread,
        incoming.folder,
        incoming.uid,
        Number(incoming.seen),
        Number(incoming.flagged),
        Number(incoming.important),
        JSON.stringify(incoming.labels),
        Number(incoming.mine),
        incoming.from.name,
        incoming.from.email,
        JSON.stringify(incoming.to),
        incoming.at,
        incoming.subject,
        incoming.text,
        incoming.html,
        incoming.header ?? null,
        incoming.refs.join(" "),
      )
    return incoming.thread
  }

  let thread = String(existing["thread"])
  if (waiting(thread)) {
    return thread
  }
  // Gmail names the real thread once a message sent from here comes back from the server.
  if (incoming.thread.startsWith("g:") && thread !== incoming.thread) {
    db()
      .prepare("update messages set thread = ? where id = ?")
      .run(incoming.thread, incoming.id)
    refresh(thread)
    ;({ thread } = incoming)
  }
  const inbox = existing["folder"] === "INBOX" && incoming.folder !== "INBOX"
  db()
    .prepare(
      `update messages set folder = ?, uid = ?, seen = ?, flagged = ?, important = ?, labels = ? where id = ?`,
    )
    .run(
      inbox ? "INBOX" : incoming.folder,
      inbox ? null : incoming.uid,
      Number(incoming.seen),
      Number(incoming.flagged),
      Number(incoming.important),
      JSON.stringify(incoming.labels),
      incoming.id,
    )
  return thread
}

/** Updates the flags of the message at a folder's UID, unless its thread has queued changes; returns its thread. */
export function flag(
  place: string,
  uid: number,
  flags: {
    seen: boolean
    flagged: boolean
    important?: boolean
    labels?: string[]
  },
) {
  const row = db()
    .prepare("select id, thread from messages where folder = ? and uid = ?")
    .get(place, uid)
  if (!row || waiting(String(row["thread"]))) {
    return
  }
  db()
    .prepare(
      `update messages set seen = ?, flagged = ?, important = coalesce(?, important), labels = coalesce(?, labels) where id = ?`,
    )
    .run(
      Number(flags.seen),
      Number(flags.flagged),
      flags.important === undefined ? null : Number(flags.important),
      flags.labels ? JSON.stringify(flags.labels) : null,
      String(row["id"]),
    )
  return String(row["thread"])
}

/** The UIDs stored for a folder. */
export function uids(place: string) {
  return db()
    .prepare("select uid from messages where folder = ? and uid is not null")
    .all(place)
    .map((row) => Number(row["uid"]))
}

/**
 * Records that messages left a folder on the server, archived or deleted
 * elsewhere, and returns their threads. Threads with queued changes keep
 * their messages where they are.
 */
export function left(place: string, gone: number[]) {
  const threads = new Set<string>()
  const find = db().prepare(
    "select id, thread from messages where folder = ? and uid = ?",
  )
  const away = db().prepare(
    "update messages set folder = null, uid = null where id = ?",
  )
  for (const uid of gone) {
    const row = find.get(place, uid)
    if (row && !waiting(String(row["thread"]))) {
      away.run(String(row["id"]))
      threads.add(String(row["thread"]))
    }
  }
  return threads
}

/** Forgets where a folder's messages were, when the server has renumbered it; returns their threads. */
export function renumbered(place: string) {
  const threads = db()
    .prepare("select distinct thread from messages where folder = ?")
    .all(place)
    .map((row) => String(row["thread"]))
  db()
    .prepare("update messages set folder = null, uid = null where folder = ?")
    .run(place)
  return threads
}

/** A stored message row as a message with its place. */
function message(row: Record<string, SQLOutputValue>): Stored {
  const refs = String(row["refs"])
  return {
    id: String(row["id"]),
    from: { name: String(row["name"]), email: String(row["address"]) },
    to: JSON.parse(String(row["recipients"])) as Message["to"],
    at: String(row["at"]),
    text: String(row["body"]),
    html: String(row["markup"]),
    folder: text(row["folder"]) ?? null,
    uid: row["uid"] === null ? null : Number(row["uid"]),
    mine: Boolean(row["mine"]),
    header: text(row["header"]),
    refs: refs ? refs.split(" ") : [],
  }
}

/** A thread's messages, oldest first, with where they live. */
export function messages(thread: string) {
  return db()
    .prepare("select * from messages where thread = ? order by at")
    .all(thread)
    .map((row) => message(row))
}

/** Rebuilds a thread's inbox row from its messages, or removes it when none are left. */
export function refresh(thread: string) {
  const rows = db()
    .prepare("select * from messages where thread = ? order by at")
    .all(thread)
  const [first] = rows
  const latest = rows.at(-1)
  if (!first || !latest) {
    db().prepare("delete from threads where id = ?").run(thread)
    return
  }

  // Whoever the thread is with: its latest sender other than the account,
  // or whom the account last wrote to.
  const all = rows.map((row) => message(row))
  let other = all.at(-1)?.to[0] ?? all.at(-1)?.from
  for (const each of all) {
    if (!each.mine) {
      other = each.from
    }
  }
  const labels = rows.flatMap(
    (row) => JSON.parse(String(row["labels"])) as string[],
  )

  db()
    .prepare(
      `insert into threads (id, subject, name, address, label, important, inbox, unread, starred, at, snippet, count)
       values (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
       on conflict (id) do update set subject = excluded.subject, name = excluded.name,
         address = excluded.address, label = excluded.label, important = excluded.important,
         inbox = excluded.inbox, unread = excluded.unread, starred = excluded.starred,
         at = excluded.at, snippet = excluded.snippet, count = excluded.count`,
    )
    .run(
      thread,
      String(first["subject"]) || "(no subject)",
      other?.name ?? "",
      other?.email ?? "",
      labels[0] ?? null,
      Number(rows.some((row) => row["important"])),
      Number(rows.some((row) => row["folder"] === "INBOX")),
      Number(rows.some((row) => row["folder"] === "INBOX" && !row["seen"])),
      Number(rows.some((row) => row["flagged"])),
      String(latest["at"]),
      String(latest["body"]).replaceAll(/\s+/gu, " ").trim().slice(0, 240),
      rows.length,
    )
}

/** A stored thread row as the renderer receives it. */
function summary(row: Record<string, SQLOutputValue>): Thread {
  return {
    id: String(row["id"]),
    split: row["important"] ? "important" : "other",
    from: { name: String(row["name"]), email: String(row["address"]) },
    subject: String(row["subject"]),
    snippet: String(row["snippet"]),
    at: String(row["at"]),
    messages: Number(row["count"]),
    unread: Boolean(row["unread"]),
    starred: Boolean(row["starred"]),
    label: text(row["label"]),
  }
}

/** Every thread in the inbox, newest first. */
export function list() {
  return db()
    .prepare("select * from threads where inbox = 1 order by at desc")
    .all()
    .map((row) => summary(row))
}

/** One thread with its messages, oldest first, or null when it is not stored. */
export function get({ id }: Input<"threads.get">) {
  const row = db().prepare("select * from threads where id = ?").get(id)
  if (!row) {
    return null
  }
  return {
    thread: summary(row),
    messages: messages(id).map((each) => ({
      id: each.id,
      from: each.from,
      to: each.to,
      at: each.at,
      text: each.text,
      html: each.html,
    })),
  }
}

/**
 * Applies a person's change to a thread's messages and rebuilds it.
 * Returns false when the thread is not stored.
 */
export function change({ id, done, starred, unread }: Input<"threads.update">) {
  if (!db().prepare("select 1 from threads where id = ?").get(id)) {
    return false
  }

  transaction(() => {
    if (done === true) {
      db()
        .prepare(
          "update messages set folder = 'archive', uid = null where thread = ? and folder = 'INBOX'",
        )
        .run(id)
    }
    if (done === false) {
      db()
        .prepare(
          "update messages set folder = 'INBOX', uid = null where thread = ? and mine = 0",
        )
        .run(id)
    }
    if (starred !== undefined) {
      db()
        .prepare("update messages set flagged = ? where thread = ?")
        .run(Number(starred), id)
    }
    if (unread === false) {
      db().prepare("update messages set seen = 1 where thread = ?").run(id)
    }
    if (unread === true) {
      db()
        .prepare(
          `update messages set seen = 0 where id = (
             select id from messages where thread = ? and folder = 'INBOX' order by at desc limit 1)`,
        )
        .run(id)
    }
  })
  refresh(id)
  return true
}

/** Queues a person's change for the server. */
export function enqueue(pending: Input<"threads.update">) {
  db()
    .prepare("insert into outbox (thread, change) values (?, ?)")
    .run(pending.id, JSON.stringify(pending))
}

/** Every change waiting for the server, oldest first. */
export function queued(): Queued[] {
  return db()
    .prepare("select * from outbox order by id")
    .all()
    .map((row) => ({
      id: Number(row["id"]),
      change: JSON.parse(String(row["change"])) as Input<"threads.update">,
      attempts: Number(row["attempts"]),
    }))
}

/** Drops a queued change, once the server has it or it can never apply. */
export function dequeue(id: number) {
  db().prepare("delete from outbox where id = ?").run(id)
}

/** Counts a failed attempt to send a queued change. */
export function retried(id: number) {
  db().prepare("update outbox set attempts = attempts + 1 where id = ?").run(id)
}
