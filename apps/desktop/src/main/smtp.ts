import type { Settings } from "#desktop/main/imap.ts"
import type { Input } from "#desktop/shared/ipc.ts"

/*
 * Sending over the account's SMTP server with nodemailer. The message is
 * built once, so the same bytes that go out can be filed in Sent on servers
 * that don't file sent mail themselves. A reply names the message it answers
 * (In-Reply-To and References), so every client threads it.
 */
import { createTransport } from "nodemailer"

import { named } from "#desktop/main/imap.ts"
import { secured } from "#desktop/shared/providers.ts"

/** A connection to the account's SMTP server. */
function transport(settings: Settings, password: string) {
  const tls = secured(settings.smtp)
  return createTransport({
    host: settings.smtp.host,
    port: settings.smtp.port,
    secure: tls,
    requireTLS: !tls,
    auth: { user: settings.email, pass: password },
  })
}

/** A sending failure as a message a person can act on. */
function explain(error: unknown, settings: Settings) {
  const { code } = error as { code?: string }
  if (code === "EAUTH") {
    return new Error(
      `${named(settings)} didn't accept that password for sending. Use an app password, not your account password.`,
      { cause: error },
    )
  }
  if (code === "ECONNECTION" || code === "ETIMEDOUT" || code === "EDNS") {
    return new Error(
      `Couldn't reach ${settings.smtp.host}:${settings.smtp.port} to send.`,
      { cause: error },
    )
  }
  return error instanceof Error ? error : new Error(String(error))
}

/** Checks that the SMTP server accepts the password, before an account is kept. */
export async function verify(settings: Settings, password: string) {
  const smtp = transport(settings, password)
  try {
    await smtp.verify()
  } catch (error) {
    throw explain(error, settings)
  } finally {
    smtp.close()
  }
}

/** Sends a draft and returns the message as sent, with its Message-ID. */
export async function deliver(
  settings: Settings,
  password: string,
  draft: Input<"messages.send">,
  answering?: { header?: string; refs: string[] },
) {
  const built = await createTransport({
    streamTransport: true,
    buffer: true,
  }).sendMail({
    from: settings.name
      ? { name: settings.name, address: settings.email }
      : settings.email,
    to: draft.to,
    cc: draft.cc,
    subject: draft.subject,
    text: draft.body,
    inReplyTo: answering?.header,
    references: answering?.header
      ? [...answering.refs, answering.header]
      : undefined,
  })
  const raw = Buffer.isBuffer(built.message)
    ? built.message
    : Buffer.from(String(built.message))

  const smtp = transport(settings, password)
  try {
    await smtp.sendMail({ envelope: built.envelope, raw })
  } catch (error) {
    throw explain(error, settings)
  } finally {
    smtp.close()
  }
  return raw
}
