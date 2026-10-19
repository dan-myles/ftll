import type { Message } from "#desktop/shared/ipc.ts"

import italic from "@fontsource/commit-mono/files/commit-mono-latin-400-italic.woff2?url"
import regular from "@fontsource/commit-mono/files/commit-mono-latin-400-normal.woff2?url"
import medium from "@fontsource/commit-mono/files/commit-mono-latin-500-normal.woff2?url"
import semibold from "@fontsource/commit-mono/files/commit-mono-latin-600-normal.woff2?url"

import { Blank, Cell, Fill, Row } from "#desktop/renderer/components/row.tsx"
import {
  margin,
  thread as columns,
  wrap,
} from "#desktop/renderer/lib/columns.ts"
import { useTheme } from "#desktop/renderer/lib/theme.ts"
import { short, stamp } from "#desktop/renderer/lib/when.ts"

/** The scheme's values the frame needs, which cannot see the app's tokens. */
const schemes = {
  dark: { bright: "#eae8e1", fg: "#a7a69e", dim: "#6b6a63", faint: "#34332f" },
  light: { bright: "#17171a", fg: "#4f4e49", dim: "#8e8c84", faint: "#cfcdc4" },
}

/** A font face for the frame, from one of the bundled files. */
function face(weight: number, style: string, file: string) {
  return `@font-face { font-family: "Commit Mono"; font-weight: ${weight}; font-style: ${style}; src: url("${new URL(file, location.href).href}") format("woff2"); }`
}

/** Parses untrusted message HTML into an inert document, which runs nothing and loads nothing. */
function parse(html: string) {
  return new DOMParser().parseFromString(html, "text/html")
}

/** The web links in a message, in order, for `gx`. */
export function links(html: string) {
  return [...parse(html).querySelectorAll("a[href]")]
    .map((anchor) => anchor.getAttribute("href") ?? "")
    .filter((href) => /^https?:/iu.test(href))
}

/**
 * One message in an open thread: folded to a row with its chevron, sender
 * and first words, or open with its header, recipients and body. The
 * message under the cursor carries the accent bar.
 */
export function MessageView({
  message,
  open,
  first,
  cursor,
  onToggle,
}: {
  message: Message
  open: boolean
  /** The first message in the thread, which no blank row precedes. */
  first: boolean
  cursor: boolean
  onToggle: () => void
}) {
  const into = cursor
    ? (node: HTMLElement | null) => node?.scrollIntoView({ block: "nearest" })
    : undefined

  if (!open) {
    return (
      <Row ref={into} onClick={onToggle}>
        <Cell w={margin} />
        <Cell
          w={columns.mark}
          className={cursor ? "text-accent" : "text-faint"}
        >
          {cursor ? "▌" : "›"}
        </Cell>
        <Cell w={columns.gap} />
        <Cell w={columns.sender} className="text-fg">
          {message.from.name}
        </Cell>
        <Fill className="text-dim">
          {message.text.replaceAll(/\s+/gu, " ")}
        </Fill>
        <Cell w={2} />
        <Cell w={columns.when} right className="text-dim">
          {short(message.at)}
        </Cell>
        <Cell w={margin} />
      </Row>
    )
  }

  return (
    <>
      {!first && <Blank />}
      <Row ref={into} onClick={onToggle}>
        <Cell w={margin} />
        <Cell w={columns.mark} className="text-accent">
          {cursor && "▌"}
        </Cell>
        <Cell w={columns.gap} />
        <Fill>
          <span className="font-medium text-bright">{message.from.name}</span>
          <span className="text-dim select-text">{`  ${message.from.email}`}</span>
        </Fill>
        <Cell w={30} right className="text-dim">
          {stamp(message.at)}
        </Cell>
        <Cell w={margin} />
      </Row>
      <Row>
        <Cell w={margin + columns.mark + columns.gap} />
        <Fill className="text-dim">
          to{" "}
          {message.to.map((person) => person.name || person.email).join(", ")}
        </Fill>
        <Cell w={margin} />
      </Row>
      <Blank />
      <div className="flex shrink-0">
        <Cell w={margin + columns.mark + columns.gap} />
        <Body html={message.html} />
      </div>
      <Blank />
    </>
  )
}

/**
 * A message's HTML, in a frame that can run nothing and fetch nothing but
 * the app's own face.
 *
 * @remarks
 * The sandbox allows no scripts, so the sender's code never runs; it keeps
 * the app's origin only so the frame's height can be read once it loads,
 * and so it can load the bundled font. The frame's own policy blocks every
 * remote load, images included, so opening a message tells no tracker it
 * was read; each image is replaced by a dim `[image  name]` row before the
 * HTML reaches the frame. Links open in the default browser through main's
 * window-open handler. The frame sets the grid's face, size and leading and
 * the scheme's colours, which it cannot see; mail that sets its own keeps
 * them.
 */
function Body({ html }: { html: string }) {
  const theme = useTheme()
  const colours = schemes[theme]

  const parsed = parse(html)
  for (const image of parsed.querySelectorAll("img")) {
    const name =
      image.getAttribute("alt") ||
      image.getAttribute("src")?.split("/").at(-1)?.split("?")[0] ||
      "image"
    const stand = parsed.createElement("span")
    stand.className = "image"
    stand.textContent = `[image\u00A0 ${name}]`
    image.replaceWith(stand)
  }

  const document = `<!doctype html>
<html>
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src 'self'">
<base target="_blank">
<style>
  ${face(400, "normal", regular)}
  ${face(400, "italic", italic)}
  ${face(500, "normal", medium)}
  ${face(600, "normal", semibold)}
  :root { color-scheme: ${theme}; }
  body { margin: 0; max-width: ${wrap}ch; color: ${colours.fg}; font: 14px/22px "Commit Mono", ui-monospace, monospace; font-variant-ligatures: none; -webkit-font-smoothing: antialiased; overflow-wrap: anywhere; }
  p, ul, ol, pre, table, blockquote, h1, h2, h3, h4, h5, h6 { margin: 0 0 22px; }
  h1, h2, h3, h4, h5, h6 { font-size: 14px; line-height: 22px; font-weight: 600; color: ${colours.bright}; }
  strong, b { font-weight: 600; color: ${colours.bright}; }
  pre, code { font: inherit; }
  a { color: ${colours.bright}; text-decoration: underline; text-decoration-color: ${colours.faint}; text-underline-offset: 3px; }
  blockquote { padding-left: 2ch; border-left: 1px solid ${colours.faint}; color: ${colours.dim}; font-style: italic; }
  .image { color: ${colours.dim}; }
  img { max-width: 100%; height: auto; }
</style>
</head>
<body>${parsed.body.innerHTML}</body>
</html>`

  return (
    <iframe
      title="Message"
      sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox"
      srcDoc={document}
      className="w-full bg-transparent"
      style={{ maxWidth: `${wrap}ch` }}
      onLoad={async (event) => {
        const frame = event.currentTarget
        const fit = () => {
          const height = frame.contentDocument?.documentElement.scrollHeight
          if (height) {
            // Kept on the grid: mail with its own spacing still ends on a row.
            frame.style.height = `${Math.ceil(height / 22) * 22}px`
          }
        }
        fit()
        // The face can finish loading after the frame does, changing its height.
        await frame.contentDocument?.fonts.ready
        fit()
      }}
    />
  )
}
