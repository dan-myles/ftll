import type { Settings } from "#desktop/main/imap.ts"
import type { Input } from "#desktop/shared/ipc.ts"
/*
 * What the renderer's account and mail channels do. Reads always come from
 * the local store; writes go to the store first and then, for an IMAP
 * account, to the server: changes through sync's queue, sent mail straight
 * over SMTP, since a person is waiting to hear that it went.
 *
 * The sample account runs the same paths against the same store and simply
 * never leaves this computer.
 */
import type { ImapFlow } from "imapflow"

import { folders, open, sent } from "#desktop/main/imap.ts"
import { notify } from "#desktop/main/ipc.ts"
import { forget, keep, recall } from "#desktop/main/keychain.ts"
import { paragraphs, parse } from "#desktop/main/mime.ts"
import { me, seed } from "#desktop/main/sample.ts"
import { deliver, verify } from "#desktop/main/smtp.ts"
import * as store from "#desktop/main/store.ts"
import { restart, sync, unwatch, watch } from "#desktop/main/sync.ts"
import { providers } from "#desktop/shared/providers.ts"

/** The signed-in account, or null before anyone has signed in. */
export function account() {
  const current = store.account()
  return current && { email: current.email, kind: current.kind }
}

/** Tells the window the account and everything shown from it changed. */
function switched() {
  restart()
  notify("account")
  notify("threads")
}

/**
 * Signs in to a mailbox: checks that both its IMAP and SMTP servers accept
 * the app password, keeps the password in the keychain, starts the store
 * over for the account, and begins the first sync.
 */
export async function connect(login: Input<"account.connect">) {
  const known = providers.find((provider) => provider.id === login.provider)
  const imap = known?.imap ?? login.imap
  const smtp = known?.smtp ?? login.smtp
  if (!imap || !smtp) {
    throw new Error("Add the IMAP and SMTP servers.")
  }
  const settings: Settings = {
    email: login.email.toLowerCase(),
    name: login.name || undefined,
    provider: login.provider,
    imap,
    smtp,
    files: known?.files ?? false,
  }

  const connection = await open(settings, login.password)
  await connection.logout()
  await verify(settings, login.password)

  await unwatch()
  await keep(login.password)
  const next = { email: settings.email, kind: "imap" as const }
  store.reset(next, settings)
  switched()
  void sync()
  void watch()
  return next
}

/** Switches to the sample mailbox, signing out first. */
export async function sample() {
  await unwatch()
  await forget()
  const next = seed()
  switched()
  return next
}

/** Signs out and deletes every stored message. */
export async function disconnect() {
  await unwatch()
  await forget()
  store.reset(null)
  switched()
}

/** Files a sent message in the account's Sent folder. */
async function filed(connection: ImapFlow, raw: Buffer) {
  const place = await sent(connection, await folders(connection))
  await connection.append(place, raw, ["\\Seen"])
}

/** Applies a person's change locally at once, then queues it for the server. */
export function update(change: Input<"threads.update">) {
  if (!store.change(change) || store.account()?.kind !== "imap") {
    return
  }
  store.enqueue(change)
  void sync()
}

/**
 * Sends a draft over SMTP and files it in Sent where the provider doesn't,
 * then shows it in its thread at once; the next sync confirms it from the
 * server by its Message-ID. A sample reply is added to its thread directly.
 */
export async function send(draft: Input<"messages.send">) {
  const current = store.account()
  if (!current) {
    throw new Error("Sign in before sending.")
  }
  const previous = draft.thread
    ? store.messages(draft.thread).at(-1)
    : undefined
  const id = `local-${Date.now()}`
  const to = draft.to.map((email) => ({ name: email, email }))

  if (current.kind === "sample") {
    if (draft.thread) {
      store.upsert({
        id,
        thread: draft.thread,
        folder: "Sent",
        uid: null,
        seen: true,
        flagged: false,
        important: true,
        labels: [],
        mine: true,
        from: me,
        to,
        at: new Date().toISOString(),
        subject: draft.subject,
        text: draft.body,
        html: paragraphs(draft.body),
        refs: [],
      })
      store.refresh(draft.thread)
    }
    notify("threads")
    return
  }

  const password = await recall()
  if (!current.settings || !password) {
    throw new Error("Sign in again before sending.")
  }
  const raw = await deliver(current.settings, password, draft, previous)

  if (!current.settings.files) {
    const connection = await open(current.settings, password)
    // The mail went out; a copy that can't be filed is not worth failing the send over.
    await filed(connection, raw).catch(() => null)
    await connection.logout()
  }

  const parsed = await parse(raw)
  const thread = draft.thread ?? `t:${parsed.header ?? id}`
  store.upsert({
    id: parsed.header ?? id,
    thread,
    folder: null,
    uid: null,
    seen: true,
    flagged: false,
    important: true,
    labels: [],
    mine: true,
    from: parsed.from,
    to: parsed.to,
    at: parsed.at ?? new Date().toISOString(),
    subject: parsed.subject,
    text: parsed.text,
    html: parsed.html,
    header: parsed.header,
    refs: parsed.refs,
  })
  store.refresh(thread)
  notify("threads")
  void sync()
}
