import type { Server } from "#desktop/shared/providers.ts"

/*
 * Connections to the account's IMAP server, and the folders FTLL uses on it.
 *
 * FTLL reads the inbox and Sent (created when missing), archives into the
 * server's archive folder (Gmail's All Mail, or a folder marked Archive,
 * created when missing), and
 * finds every message by its Message-ID rather than by UID, since UIDs change
 * when a message moves between folders.
 */
import { ImapFlow } from "imapflow"

import { providers, secured } from "#desktop/shared/providers.ts"

/** How FTLL reaches an account's mail; the password is kept apart, in the keychain. */
export interface Settings {
  email: string
  /** The name mail is sent under, when the person gave one. */
  name?: string
  provider: string
  imap: Server
  smtp: Server
  /** The provider files sent mail in Sent itself. */
  files: boolean
}

/** The folders FTLL works with on an account. */
export interface Folders {
  inbox: string
  sent?: string
  archive?: string
}

/** A new, unconnected client for the account's IMAP server. */
export function client(settings: Settings, password: string) {
  const tls = secured(settings.imap)
  return new ImapFlow({
    host: settings.imap.host,
    port: settings.imap.port,
    secure: tls,
    doSTARTTLS: tls ? undefined : true,
    auth: { user: settings.email, pass: password },
    logger: false,
    clientInfo: { name: "FTLL" },
    maxIdleTime: 5 * 60_000,
  })
}

/** Connects to the account's IMAP server, explaining a refusal in words a person can act on. */
export async function open(settings: Settings, password: string) {
  const connection = client(settings, password)
  try {
    await connection.connect()
  } catch (error) {
    throw explain(error, settings)
  }
  return connection
}

/** The provider's name, or the server's address for one FTLL doesn't know. */
export function named(settings: Settings) {
  return (
    providers.find((provider) => provider.id === settings.provider)?.name ??
    settings.imap.host
  )
}

/** A connection or sign-in failure as a message a person can act on. */
export function explain(error: unknown, settings: Settings) {
  const details = error as {
    authenticationFailed?: boolean
    code?: string
    message?: string
  }
  if (details.authenticationFailed) {
    return new Error(
      `${named(settings)} didn't accept that password. Use an app password, not your account password.`,
      { cause: error },
    )
  }
  if (
    details.code === "ENOTFOUND" ||
    details.code === "ECONNREFUSED" ||
    details.code === "ETIMEDOUT" ||
    details.code === "EHOSTUNREACH"
  ) {
    return new Error(
      `Couldn't reach ${settings.imap.host}:${settings.imap.port}. Check the address and your connection.`,
      { cause: error },
    )
  }
  return error instanceof Error ? error : new Error(String(error))
}

/** Whether the server is Gmail's, which labels and threads mail itself. */
export function gmail(connection: ImapFlow) {
  return connection.capabilities.has("X-GM-EXT-1")
}

/** The account's inbox, Sent, and archive folders, by the roles the server marks them with. */
export async function folders(connection: ImapFlow): Promise<Folders> {
  const all = await connection.list()
  const role = (use: string) =>
    all.find((folder) => folder.specialUse === use)?.path

  return {
    inbox: "INBOX",
    sent: role("\\Sent") ?? all.find((folder) => folder.path === "Sent")?.path,
    archive: gmail(connection)
      ? role("\\All")
      : (role("\\Archive") ??
        all.find((folder) => folder.path === "Archive")?.path),
  }
}

/** The archive folder, created as `Archive` on a server that has none. */
export async function archive(connection: ImapFlow, known: Folders) {
  if (known.archive) {
    return known.archive
  }
  await connection.mailboxCreate("Archive")
  return "Archive"
}

/** The Sent folder, created as `Sent` on a server that has none. */
export async function sent(connection: ImapFlow, known: Folders) {
  if (known.sent) {
    return known.sent
  }
  await connection.mailboxCreate("Sent")
  return "Sent"
}

/** The UIDs in a folder of the messages with these Message-IDs. */
export async function locate(
  connection: ImapFlow,
  folder: string,
  headers: string[],
) {
  if (headers.length === 0) {
    return []
  }
  const lock = await connection.getMailboxLock(folder)
  try {
    const found = await connection.search(
      { or: headers.map((header) => ({ header: { "message-id": header } })) },
      { uid: true },
    )
    return found || []
  } finally {
    lock.release()
  }
}
