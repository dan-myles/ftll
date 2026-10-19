/*
 * Mail as it arrives, parsed by mailparser: every charset and transfer
 * encoding decoded, HTML-only mail given a plain-text form for previews (by a
 * plain tag stripper: mailparser's own shouts headings and prints image
 * URLs), and plain-text mail given HTML. Attachments are left out; the reading view
 * shows message bodies only.
 *
 * Mail is sorted into the Other split when it was sent to a list rather than
 * to the person: it carries List-Id or List-Unsubscribe, or says it is bulk
 * or automatic.
 */
import type { AddressObject } from "mailparser"

import { simpleParser } from "mailparser"

/** Escapes text for HTML. */
export function escape(text: string) {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
}

/** Plain text as HTML: paragraphs and line breaks. */
export function paragraphs(text: string) {
  return escape(text.trim())
    .split(/\n\s*\n/u)
    .map((paragraph) => `<p>${paragraph.replaceAll("\n", "<br>")}</p>`)
    .join("\n")
}

const entities: Record<string, string> = {
  amp: "&",
  lt: "<",
  gt: ">",
  quot: '"',
  apos: "'",
  nbsp: " ",
  ndash: "–",
  mdash: "—",
  hellip: "…",
  lsquo: "‘",
  rsquo: "’",
  ldquo: "“",
  rdquo: "”",
  copy: "©",
  reg: "®",
  trade: "™",
  euro: "€",
  middot: "·",
  bull: "•",
}

/** HTML as plain text, for previews of mail that has no text part. */
function plain(html: string) {
  return html
    .replaceAll(/<(?<tag>style|script|head)[\s\S]*?<\/\k<tag>>/giu, " ")
    .replaceAll(/<br\s*\/?>|<\/(?:p|div|tr|h\d|li)>/giu, "\n")
    .replaceAll(/<[^>]+>/gu, " ")
    .replaceAll(/&(?<name>#\d+|#x[\da-f]+|\w+);/giu, (match, name: string) => {
      if (/^#x/iu.test(name)) {
        return String.fromCodePoint(Number.parseInt(name.slice(2), 16))
      }
      if (name.startsWith("#")) {
        return String.fromCodePoint(Number(name.slice(1)))
      }
      return entities[name.toLowerCase()] ?? match
    })
    .replaceAll(/[ \t]+/gu, " ")
    .replaceAll(/ *\n */gu, "\n")
    .replaceAll(/\n{3,}/gu, "\n\n")
    .trim()
}

/** Every address in a parsed address header. */
function people(field: AddressObject | AddressObject[] | undefined) {
  if (!field) {
    return []
  }
  return (Array.isArray(field) ? field : [field])
    .flatMap((object) => object.value)
    .filter((person) => person.address)
    .map((person) => ({
      name: person.name || person.address || "",
      email: (person.address ?? "").toLowerCase(),
    }))
}

/** A raw message, parsed into what the store keeps. */
export async function parse(source: Buffer) {
  const mail = await simpleParser(source, {
    skipHtmlToText: true,
    skipImageLinks: true,
  })
  const { headers } = mail
  const precedence = String(headers.get("precedence") ?? "").toLowerCase()
  const automatic = String(headers.get("auto-submitted") ?? "no").toLowerCase()
  const references = Array.isArray(mail.references)
    ? mail.references
    : (mail.references?.split(/\s+/u) ?? [])
  // Without its own HTML-to-text, mailparser leaves `text` empty for HTML-only mail.
  const text = (mail.text || (mail.html ? plain(mail.html) : "")).trim()

  return {
    header: mail.messageId,
    refs: [
      ...new Set(
        [...references, mail.inReplyTo].filter((ref): ref is string =>
          Boolean(ref),
        ),
      ),
    ],
    subject: mail.subject?.trim() ?? "",
    from: people(mail.from)[0] ?? { name: "Unknown sender", email: "" },
    to: [...people(mail.to), ...people(mail.cc)],
    at: mail.date?.toISOString(),
    text,
    html: mail.html || mail.textAsHtml || paragraphs(text),
    bulk:
      // mailparser gathers every List-* header under `list`.
      headers.has("list") ||
      headers.has("list-id") ||
      headers.has("list-unsubscribe") ||
      ["bulk", "list", "junk"].includes(precedence) ||
      automatic !== "no",
  }
}
