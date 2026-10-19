import type { Folders } from "#desktop/main/imap.ts"
import type { Output } from "#desktop/shared/ipc.ts"
/*
 * Keeps the local store in step with the account's IMAP server.
 *
 * A pass first sends every queued change, so the server has the person's
 * changes before anything is read back. Then it pulls the inbox and Sent:
 * the newest messages in full the first time; afterwards only messages with
 * UIDs above the last one seen, the flags that changed (only those, on
 * servers with CONDSTORE), and which messages left the folder. A folder the
 * server has renumbered (a new UIDVALIDITY) is read again from the start.
 *
 * Passes run when the app starts, every few minutes, when the window gains
 * focus, right after a change is queued, and the moment the server announces
 * new mail on a connection that idles in the inbox (IMAP IDLE). Only one pass
 * runs at a time; a pass asked for during another is folded into it. Being
 * offline is a state, not an error: changes wait in the queue.
 */
import type { FetchMessageObject, ImapFlow } from "imapflow"

import {
  archive,
  client,
  explain,
  folders,
  gmail,
  locate,
  open,
} from "#desktop/main/imap.ts"
import { notify } from "#desktop/main/ipc.ts"
import { recall } from "#desktop/main/keychain.ts"
import { parse } from "#desktop/main/mime.ts"
import * as store from "#desktop/main/store.ts"

/** How many of a folder's newest messages the first pass reads. */
const depth = 200

/** How much of a message is read; attachments past this are skipped. */
const cap = 2_000_000

/** Queued changes the server keeps refusing are dropped after this many tries. */
const tries = 5

/** How long the idle connection waits before reconnecting after it drops. */
const backoff = 30_000

let status: Output<"sync.status"> = { state: "idle", pending: 0 }
let running: Promise<void> | undefined
let again = false

/** Where sync stands. */
export function state() {
  return { ...status, pending: store.queued().length }
}

/** Updates the status and tells the window. */
function report(next: Partial<Output<"sync.status">>) {
  status = { ...status, ...next }
  notify("sync")
}

/** Whether the server answered a command with a refusal, rather than the connection failing. */
function refused(error: unknown) {
  return (
    typeof error === "object" &&
    error !== null &&
    "responseStatus" in error &&
    Boolean(error.responseStatus)
  )
}

/** UIDs as an IMAP sequence set, such as `1:4,7,9:12`. */
function ranges(all: number[]) {
  const sorted = [...new Set(all)]
  sorted.sort((a, b) => a - b)
  const parts: string[] = []
  let [start] = sorted
  let end = start
  for (const uid of sorted.slice(1)) {
    if (end !== undefined && uid === end + 1) {
      end = uid
      continue
    }
    parts.push(start === end ? String(start) : `${start}:${end}`)
    start = uid
    end = uid
  }
  if (start !== undefined) {
    parts.push(start === end ? String(start) : `${start}:${end}`)
  }
  return parts.join(",")
}

/** Runs `work` with a folder selected. */
async function inside<T>(
  connection: ImapFlow,
  folder: string,
  work: () => Promise<T>,
) {
  const lock = await connection.getMailboxLock(folder)
  try {
    return await work()
  } finally {
    lock.release()
  }
}

/** Sends one queued change to the server, finding its messages by Message-ID. */
async function apply(
  connection: ImapFlow,
  places: Folders,
  change: store.Queued["change"],
) {
  const all = store.messages(change.id)
  const headers = all.flatMap((message) => message.header ?? [])
  const theirs = all.flatMap((message) =>
    message.mine ? [] : (message.header ?? []),
  )

  if (change.done === true) {
    const found = await locate(connection, places.inbox, headers)
    if (found.length > 0) {
      const target = await archive(connection, places)
      await inside(connection, places.inbox, () =>
        connection.messageMove(found, target, { uid: true }),
      )
    }
  }
  if (change.done === false) {
    const target = await archive(connection, places)
    const found = await locate(connection, target, theirs)
    if (found.length > 0) {
      await inside(connection, target, () =>
        connection.messageMove(found, places.inbox, { uid: true }),
      )
    }
  }
  if (change.starred !== undefined) {
    const found = await locate(connection, places.inbox, headers)
    if (found.length > 0) {
      await inside(connection, places.inbox, () =>
        change.starred
          ? connection.messageFlagsAdd(found, ["\\Flagged"], { uid: true })
          : connection.messageFlagsRemove(found, ["\\Flagged"], { uid: true }),
      )
    }
  }
  if (change.unread !== undefined) {
    // Marking unread touches only the latest message in the inbox, as Gmail does.
    let latest: string | undefined
    for (const message of all) {
      if (message.folder === "INBOX" && message.header) {
        latest = message.header
      }
    }
    let which = headers
    if (change.unread) {
      which = latest ? [latest] : []
    }
    const found = await locate(connection, places.inbox, which)
    if (found.length > 0) {
      await inside(connection, places.inbox, () =>
        change.unread
          ? connection.messageFlagsRemove(found, ["\\Seen"], { uid: true })
          : connection.messageFlagsAdd(found, ["\\Seen"], { uid: true }),
      )
    }
  }
}

/**
 * Sends queued changes to the server, oldest first. Offline, it stops and
 * keeps the rest; a change the server keeps refusing is dropped so it cannot
 * block the queue.
 */
async function flush(connection: ImapFlow, places: Folders) {
  for (const queued of store.queued()) {
    try {
      // oxlint-disable-next-line no-await-in-loop -- Changes reach the server in the order they were made.
      await apply(connection, places, queued.change)
    } catch (error) {
      if (!refused(error)) {
        throw error
      }
      if (queued.attempts + 1 < tries) {
        store.retried(queued.id)
        throw error
      }
    }
    store.dequeue(queued.id)
  }
}

/** A fetched message as the store keeps it. */
async function incoming(
  raw: FetchMessageObject,
  place: string,
  validity: string,
  me: string,
  labelled: boolean,
): Promise<store.Incoming | undefined> {
  if (!raw.source) {
    return
  }
  const parsed = await parse(raw.source)
  const id = parsed.header ?? `${place}#${validity}#${raw.uid}`
  const labels = [...(raw.labels ?? [])]
  const flags = raw.flags ?? new Set<string>()

  return {
    id,
    // Gmail threads mail itself; elsewhere `pull` joins replies as it stores them.
    thread: labelled && raw.threadId ? `g:${raw.threadId}` : "",
    folder: place,
    uid: raw.uid,
    seen: flags.has("\\Seen"),
    flagged: flags.has("\\Flagged"),
    important: labelled ? labels.includes("\\Important") : !parsed.bulk,
    labels: labels.filter((label) => !label.startsWith("\\")),
    mine: parsed.from.email === me.toLowerCase(),
    from: parsed.from,
    to: parsed.to,
    at: parsed.at ?? new Date(raw.internalDate ?? Date.now()).toISOString(),
    subject: parsed.subject,
    text: parsed.text,
    html: parsed.html,
    header: parsed.header,
    refs: parsed.refs,
  }
}

/** Reads the new messages of the selected folder: the newest few on a first read, else every UID above the last seen. */
async function arrivals(
  connection: ImapFlow,
  known: { next: number } | undefined,
  exists: number,
  next: number,
  labelled: boolean,
) {
  const fetched: FetchMessageObject[] = []
  const query = {
    uid: true,
    flags: true,
    internalDate: true,
    source: { maxLength: cap },
    threadId: labelled,
    labels: labelled,
  }
  if (!known && exists > 0) {
    const start = Math.max(1, exists - depth + 1)
    for await (const raw of connection.fetch(`${start}:*`, query)) {
      fetched.push(raw)
    }
  }
  if (known && next > known.next) {
    for await (const raw of connection.fetch(`${known.next}:*`, query, {
      uid: true,
    })) {
      // `N:*` always includes the newest message, even when it is older than N.
      if (raw.uid >= known.next) {
        fetched.push(raw)
      }
    }
  }
  return fetched
}

/** Updates the flags of stored messages in the selected folder, only those changed when the server can say. */
async function reflag(
  connection: ImapFlow,
  place: string,
  since: bigint | undefined,
  labelled: boolean,
) {
  const touched = new Set<string>()
  const range = since === undefined ? ranges(store.uids(place)) : "1:*"
  if (!range) {
    return touched
  }
  for await (const raw of connection.fetch(
    range,
    { uid: true, flags: true, labels: labelled },
    { uid: true, changedSince: since },
  )) {
    const flags = raw.flags ?? new Set<string>()
    const labels = raw.labels ? [...raw.labels] : undefined
    const thread = store.flag(place, raw.uid, {
      seen: flags.has("\\Seen"),
      flagged: flags.has("\\Flagged"),
      important: labels?.includes("\\Important"),
      labels: labels?.filter((label) => !label.startsWith("\\")),
    })
    if (thread) {
      touched.add(thread)
    }
  }
  return touched
}

/** Brings one folder up to date, and returns the threads that changed. */
async function pull(connection: ImapFlow, place: string, me: string) {
  const labelled = gmail(connection)
  const lock = await connection.getMailboxLock(place, { readOnly: true })
  const touched = new Set<string>()

  try {
    const box = connection.mailbox
    if (!box) {
      return touched
    }
    const validity = String(box.uidValidity)
    const before = store.folder(place)
    const known = before?.validity === validity ? before : undefined
    if (before && !known) {
      for (const thread of store.renumbered(place)) {
        touched.add(thread)
      }
    }

    const fetched = await arrivals(
      connection,
      known,
      box.exists,
      box.uidNext,
      labelled,
    )
    const parsed = await Promise.all(
      fetched.map((raw) => incoming(raw, place, validity, me, labelled)),
    )
    // Oldest first, so a reply finds the message it answers already stored.
    const ordered = parsed.filter((each) => each !== undefined)
    ordered.sort((a, b) => a.at.localeCompare(b.at))
    for (const message of ordered) {
      touched.add(
        store.upsert({
          ...message,
          thread:
            message.thread ||
            (store.related(message.header, message.refs) ?? `t:${message.id}`),
        }),
      )
    }

    if (known) {
      const since =
        known.modseq && box.highestModseq ? BigInt(known.modseq) : undefined
      for (const thread of await reflag(connection, place, since, labelled)) {
        touched.add(thread)
      }
      const present = new Set(
        (await connection.search({ all: true }, { uid: true })) || [],
      )
      const gone = store.uids(place).filter((uid) => !present.has(uid))
      for (const thread of store.left(place, gone)) {
        touched.add(thread)
      }
    }

    store.saw(place, {
      validity,
      next: box.uidNext,
      modseq: box.highestModseq?.toString(),
    })
  } finally {
    lock.release()
  }

  for (const thread of touched) {
    store.refresh(thread)
  }
  return touched
}

/** The signed-in IMAP account with its password, or undefined for the sample or nobody. */
async function signedIn() {
  const account = store.account()
  if (account?.kind !== "imap" || !account.settings) {
    return
  }
  const password = await recall()
  if (!password) {
    report({ state: "error", message: "Sign in again to keep syncing." })
    return
  }
  return { email: account.email, settings: account.settings, password }
}

/** One pass: send queued changes, then pull the inbox and Sent. */
async function pass() {
  const account = await signedIn()
  if (!account) {
    return
  }

  report({ state: "syncing", message: undefined })
  let connection: ImapFlow | undefined
  try {
    connection = await open(account.settings, account.password)
    const places = await folders(connection)
    await flush(connection, places)
    await pull(connection, places.inbox, account.email)
    if (places.sent) {
      await pull(connection, places.sent, account.email)
    }
    notify("threads")
    report({ state: "idle", at: new Date().toISOString() })
  } catch (error) {
    const signIn = Boolean(
      (error as { authenticationFailed?: boolean }).authenticationFailed,
    )
    report(
      refused(error) || signIn
        ? {
            state: "error",
            message: explain(error, account.settings).message,
          }
        : {
            state: "offline",
            message: "Offline. Changes will sync when you're back.",
          },
    )
  } finally {
    await connection?.logout().catch(() => null)
  }
}

/** Starts a pass, or folds the request into the one running. */
export async function sync(): Promise<void> {
  if (running) {
    again = true
    return running
  }
  running = pass()
  await running
  running = undefined
  if (again) {
    again = false
    await sync()
  }
}

let watcher: ImapFlow | undefined

/**
 * Keeps a connection idling in the inbox, so new mail starts a pass the
 * moment the server announces it. It reconnects after a drop until stopped.
 */
export async function watch() {
  await unwatch()
  const account = await signedIn()
  if (!account) {
    return
  }

  const connection = client(account.settings, account.password)
  watcher = connection
  for (const event of ["exists", "expunge", "flags"]) {
    connection.on(event, () => {
      void sync()
    })
  }
  connection.on("error", () => null)
  connection.on("close", () => {
    if (watcher === connection) {
      setTimeout(() => {
        if (watcher === connection) {
          void watch()
        }
      }, backoff)
    }
  })

  try {
    await connection.connect()
    await connection.mailboxOpen("INBOX", { readOnly: true })
  } catch {
    connection.close()
  }
}

/** Stops the idling connection. */
export async function unwatch() {
  const current = watcher
  watcher = undefined
  await current?.logout().catch(() => null)
}

/** Resets the status, for a new account. */
export function restart() {
  status = { state: "idle", pending: 0 }
  notify("sync")
}
