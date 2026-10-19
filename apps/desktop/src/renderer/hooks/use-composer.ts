import type { Command } from "#desktop/renderer/components/command-line.tsx"
import type { Input } from "#desktop/renderer/components/field.tsx"
import type { Bindings } from "#desktop/renderer/hooks/use-keys.ts"
import type { Draft } from "#desktop/shared/ipc.ts"

import { useRef, useState } from "react"

import { useMode } from "#desktop/renderer/lib/mode.ts"
import { ask, say } from "#desktop/renderer/lib/undo.ts"
import { draft as schema } from "#desktop/shared/ipc.ts"

/** A composer's fields, in the order Tab walks them. */
export type Name = "to" | "cc" | "subject" | "body"

/** A draft as it is typed: recipients as one line each. */
interface Text {
  to: string
  cc: string
  subject: string
  body: string
}

/** Recipients typed as one line, separated by commas or spaces. */
function addresses(line: string) {
  return line.split(/[\s,;]+/u).filter(Boolean)
}

function from(initial: Draft): Text {
  return {
    to: initial.to.join(", "),
    cc: (initial.cc ?? []).join(", "),
    subject: initial.subject,
    body: initial.body,
  }
}

/**
 * A composer's state and keys: the draft as typed, which field the cursor is
 * on, and what normal mode does inside it.
 *
 * @remarks
 * Opening a composer enters insert mode in the body for a reply, or `to` for
 * a new message. Escape leaves insert; `i` and `a` return; Escape again
 * closes an empty draft or asks before discarding one. `C-Enter` and `ZZ`
 * send, `ZQ` discards. The draft is checked against the schema main
 * applies, so a mistake shows in the command line instead of failing in
 * main. The hook stays mounted with no draft, so a screen can call it
 * unconditionally; its state starts over when a new `initial` arrives.
 */
export function useComposer({
  initial,
  reply,
  onSend,
  onClose,
}: {
  initial: Draft | undefined
  /** A reply has only a body; its recipients and subject are fixed. */
  reply?: boolean
  onSend: (draft: Draft) => void
  onClose: () => void
}) {
  const mode = useMode()
  const order: Name[] = reply ? ["body"] : ["to", "cc", "subject", "body"]
  const [seen, setSeen] = useState(initial)
  const [text, setText] = useState<Text>(() =>
    from(initial ?? { to: [], subject: "", body: "" }),
  )
  const [field, setField] = useState<Name>(order[0] ?? "body")
  const refs = useRef<Partial<Record<Name, Input | null>>>({})

  if (seen !== initial) {
    setSeen(initial)
    setText(from(initial ?? { to: [], subject: "", body: "" }))
    setField(order[0] ?? "body")
  }

  const open = initial !== undefined
  const empty = reply
    ? !text.body.trim()
    : !(text.to || text.cc || text.subject || text.body).trim()

  function focus(name: Name) {
    setField(name)
    refs.current[name]?.focus()
  }

  function step(by: number) {
    const at = order.indexOf(field)
    focus(order[(at + by + order.length) % order.length] ?? field)
  }

  function submit() {
    const result = schema.safeParse({
      to: addresses(text.to),
      cc: text.cc.trim() ? addresses(text.cc) : undefined,
      subject: text.subject,
      body: text.body,
      thread: initial?.thread,
    })
    if (!result.success) {
      say({ verb: result.error.issues[0]?.message ?? "not sent", error: true })
      return
    }
    onSend(result.data)
  }

  function leave() {
    if (empty) {
      onClose()
      return
    }
    ask("discard draft?", onClose)
  }

  const keys: Bindings = open
    ? {
        Escape: leave,
        i: () => focus(field),
        a: () => focus(field),
        "C-Enter": submit,
        "Z Z": submit,
        "Z Q": onClose,
        "g f": () => focus(order[0] ?? "body"),
        Tab: () => step(1),
        "S-Tab": () => step(-1),
      }
    : {}

  const commands: Command[] = open
    ? [
        { name: "send", key: "C-Enter", run: submit },
        { name: "discard", key: "Z Q", run: onClose },
      ]
    : []

  function hints() {
    if (!open) {
      return
    }
    if (mode === "insert") {
      return [
        { key: "Esc", label: "normal" },
        ...(reply ? [] : [{ key: "Tab", label: "next field" }]),
        { key: "C-Enter", label: "send" },
        { key: ":discard", label: "" },
      ]
    }
    return [
      { key: "i", label: "insert" },
      { key: "Esc", label: "close" },
      { key: "ZZ", label: "send" },
      { key: "ZQ", label: "discard" },
    ]
  }

  /** Remembers a field's element, so `i` and Tab can focus it. */
  function register(name: Name, node: Input | null) {
    refs.current[name] = node
  }

  return {
    open,
    reply: reply ?? false,
    text,
    setText,
    field,
    focus,
    step,
    register,
    order,
    submit,
    keys,
    commands,
    hints: hints(),
  }
}

/** What `useComposer` returns, for the view that draws it. */
export type Composer = ReturnType<typeof useComposer>
