/*
 * The mail providers FTLL knows how to reach, with their IMAP and SMTP
 * servers and where their users create an app password. Any other provider
 * works too: the person types its servers in. Kept free of zod so both the
 * renderer's connect screen and main's sync can import it.
 */

/** A mail server's address, and whether it speaks TLS from the first byte or upgrades with STARTTLS. */
export interface Server {
  host: string
  port: number
  /** TLS from the start; when unset, decided by the port. */
  tls?: boolean
}

/** A provider with known servers. */
export interface Provider {
  id: "gmail" | "icloud" | "fastmail" | "yahoo"
  name: string
  imap: Server
  smtp: Server
  /** Where an app password is created. */
  passwords: string
  /** What the person needs to know before creating one. */
  hint: string
  /** The provider files mail its SMTP server sends in Sent itself, so FTLL must not add a copy. */
  files: boolean
}

export const providers: Provider[] = [
  {
    id: "gmail",
    name: "Gmail",
    imap: { host: "imap.gmail.com", port: 993 },
    smtp: { host: "smtp.gmail.com", port: 465 },
    passwords: "https://myaccount.google.com/apppasswords",
    hint: "Turn on 2-Step Verification, then create an app password. Use it here instead of your Google password.",
    files: true,
  },
  {
    id: "icloud",
    name: "iCloud",
    imap: { host: "imap.mail.me.com", port: 993 },
    smtp: { host: "smtp.mail.me.com", port: 587 },
    passwords: "https://account.apple.com",
    hint: "Under Sign-In and Security, create an app-specific password and use it here.",
    files: false,
  },
  {
    id: "fastmail",
    name: "Fastmail",
    imap: { host: "imap.fastmail.com", port: 993 },
    smtp: { host: "smtp.fastmail.com", port: 465 },
    passwords: "https://app.fastmail.com/settings/security",
    hint: "Under Privacy & Security, create an app password with IMAP and SMTP access.",
    files: false,
  },
  {
    id: "yahoo",
    name: "Yahoo",
    imap: { host: "imap.mail.yahoo.com", port: 993 },
    smtp: { host: "smtp.mail.yahoo.com", port: 465 },
    passwords: "https://login.yahoo.com/account/security",
    hint: "Under Account Security, generate an app password and use it here.",
    files: false,
  },
]

/** Whether a port conventionally speaks TLS from the first byte: 993 and 465 do; 143 and 587 upgrade with STARTTLS. */
export function implicit(port: number) {
  return port === 993 || port === 465
}

/** Whether a server speaks TLS from the first byte, rather than upgrading with STARTTLS. */
export function secured(server: Server) {
  return server.tls ?? implicit(server.port)
}
