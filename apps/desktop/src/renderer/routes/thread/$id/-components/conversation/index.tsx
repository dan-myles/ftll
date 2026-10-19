import type { Command } from "#desktop/renderer/components/command-line.tsx"
import type { Bindings } from "#desktop/renderer/hooks/use-keys.ts"
import type { Draft, Message, Thread, splits } from "#desktop/shared/ipc.ts"

import { useNavigate } from "@tanstack/react-router"
import { useState } from "react"

import { Body } from "#desktop/renderer/components/composer.tsx"
import { Blank, Cell, Fill, Row } from "#desktop/renderer/components/row.tsx"
import { Screen } from "#desktop/renderer/components/screen.tsx"
import { useChange } from "#desktop/renderer/hooks/use-change.ts"
import { useComposer } from "#desktop/renderer/hooks/use-composer.ts"
import { useSend } from "#desktop/renderer/hooks/use-send.ts"
import { margin, thread as columns } from "#desktop/renderer/lib/columns.ts"
import { act, say } from "#desktop/renderer/lib/undo.ts"

import { MessageView, links } from "./message.tsx"

type Split = (typeof splits)[number]

/** The subject a reply carries. */
function re(subject: string) {
  return subject.startsWith("Re:") ? subject : `Re: ${subject}`
}

/** A reply to one message in a thread: to its sender, or to everyone but `me` with `all`. */
function answer(
  thread: Thread,
  message: Message,
  me: string,
  all = false,
): Draft {
  const others = all ? message.to.map((person) => person.email) : []
  return {
    to: [...new Set([message.from.email, ...others])].filter(
      (email) => email !== me,
    ),
    subject: re(thread.subject),
    body: "",
    thread: thread.id,
  }
}

/** Scrolls the thread by half a screen of rows, for `C-d` and `C-u`. */
function scroll(step: number) {
  const pane = document.querySelector("[data-pane]")
  pane?.scrollBy({ top: step * Math.floor(pane.clientHeight / 44) * 22 })
}

/**
 * An open thread, read from the keyboard: the cursor walks the messages,
 * folding and unfolding them; `J` and `K` move to the next and previous
 * threads; `r` opens a reply under the thread in insert mode.
 *
 * @remarks
 * Messages are oldest first, and every one but the latest starts folded to
 * one row. The route keys this component by thread, so folding and an
 * unfinished reply start over when another thread opens.
 */
export function Conversation({
  thread,
  messages,
  threads,
  split,
  me,
  replying,
}: {
  thread: Thread
  messages: Message[]
  threads: Thread[]
  split: Split
  me: string
  replying: boolean
}) {
  const navigate = useNavigate()
  const change = useChange()
  const latest = messages.at(-1)
  const [open, setOpen] = useState(() => new Set(latest ? [latest.id] : []))
  const [reply, setReply] = useState<Draft | undefined>(() =>
    replying && latest ? answer(thread, latest, me) : undefined,
  )
  const [cursor, setCursor] = useState(
    replying ? messages.length : messages.length - 1,
  )
  const send = useSend(setReply)
  const composer = useComposer({
    initial: reply,
    reply: true,
    onSend: (sent) => {
      setReply(undefined)
      setCursor(messages.length - 1)
      send(sent, thread.from.name)
    },
    onClose: () => {
      setReply(undefined)
      setCursor(messages.length - 1)
    },
  })

  const index = threads.findIndex((each) => each.id === thread.id)
  const next = threads[index + 1]
  const previous = index > 0 ? threads[index - 1] : undefined
  /** The rows the cursor can rest on: each message, then the reply. */
  const count = messages.length + (reply ? 1 : 0)
  const under = messages[cursor]

  function back() {
    void navigate({ to: "/", search: { split, selected: thread.id } })
  }

  function read(target: Thread | undefined) {
    if (!target) {
      return
    }
    change.mutate({ id: target.id, unread: false })
    void navigate({
      to: "/thread/$id",
      params: { id: target.id },
      search: { split },
    })
  }

  function done() {
    const { id } = thread
    change.mutate({ id, done: true })
    act({
      toast: {
        verb: "done",
        object: thread.subject,
        context: `· ${thread.from.name}`,
      },
      undo: () => change.mutate({ id, done: false }),
      redo: () => change.mutate({ id, done: true }),
    })
    if (next ?? previous) {
      read(next ?? previous)
      return
    }
    back()
  }

  function respond(all: boolean) {
    if (!latest) {
      return
    }
    setReply(answer(thread, latest, me, all))
    setCursor(messages.length)
  }

  function star() {
    change.mutate({ id: thread.id, starred: !thread.starred })
  }

  function unread() {
    change.mutate({ id: thread.id, unread: true })
    back()
  }

  function toggle(id: string | undefined) {
    if (!id) {
      return
    }
    setOpen((ids) => {
      const after = new Set(ids)
      if (after.has(id)) {
        after.delete(id)
        return after
      }
      return after.add(id)
    })
  }

  function move(step: number) {
    setCursor((at) => Math.max(0, Math.min(count - 1, at + step)))
  }

  function visit() {
    const [href] = under ? links(under.html) : []
    if (!href) {
      say({ verb: "no link in this message", error: true })
      return
    }
    window.open(href)
  }

  const keys: Bindings = {
    j: () => move(1),
    ArrowDown: () => move(1),
    k: () => move(-1),
    ArrowUp: () => move(-1),
    "g g": () => setCursor(0),
    G: () => setCursor(count - 1),
    "C-d": () => scroll(1),
    "C-u": () => scroll(-1),
    Enter: () => toggle(under?.id),
    l: () => toggle(under?.id),
    "z a": () => toggle(under?.id),
    "z R": () => setOpen(new Set(messages.map((message) => message.id))),
    "z M": () => setOpen(new Set()),
    J: () => read(next),
    K: () => read(previous),
    h: back,
    Escape: back,
    q: back,
    e: done,
    s: star,
    u: unread,
    r: () => respond(false),
    R: () => respond(true),
    "g x": visit,
    ...composer.keys,
  }

  const commands: Command[] = [
    { name: "archive", key: "e", run: done },
    { name: "star", key: "s", run: star },
    { name: "unread", key: "u", run: unread },
    { name: "reply", key: "r", run: () => respond(false) },
    { name: "replyall", key: "R", run: () => respond(true) },
    { name: "open", key: "Enter", run: () => toggle(under?.id) },
    { name: "next", key: "J", run: () => read(next) },
    { name: "previous", key: "K", run: () => read(previous) },
    { name: "q", key: "h", run: back },
    ...composer.commands,
  ]

  return (
    <Screen
      where={reply ? `reply · ${thread.subject}` : split}
      pos={`${Math.min(cursor + 1, messages.length)}/${messages.length}`}
      hints={composer.hints}
      keys={keys}
      commands={commands}
      split={split}
    >
      <Blank n={2} />
      <Row>
        <Cell w={margin} />
        <Fill className="text-dim">
          <button type="button" onClick={back}>
            ‹ {split}
          </button>
        </Fill>
        <Cell w={30} right className="text-dim">
          {index !== -1 && `${index + 1}/${threads.length}`}
        </Cell>
        <Cell w={margin} />
      </Row>
      <Blank />
      <div data-pane className="flex min-h-0 flex-1 flex-col overflow-y-auto">
        <Row>
          <Cell w={margin} />
          <Fill className="font-semibold text-bright select-text">
            {thread.subject}
          </Fill>
          <Cell w={30} right className="text-dim">
            {[
              thread.label?.toLowerCase(),
              messages.length === 1
                ? "1 message"
                : `${messages.length} messages`,
            ]
              .filter(Boolean)
              .join(" · ")}
          </Cell>
          <Cell w={margin} />
        </Row>
        <Blank />
        {messages.map((message, at) => (
          <MessageView
            key={message.id}
            message={message}
            open={open.has(message.id)}
            first={at === 0}
            cursor={at === cursor}
            onToggle={() => {
              setCursor(at)
              toggle(message.id)
            }}
          />
        ))}
        {reply && (
          <>
            <Blank />
            <Row ref={(node) => node?.scrollIntoView({ block: "nearest" })}>
              <Cell w={margin} />
              <Cell w={columns.mark} className="text-accent">
                {cursor === messages.length && "▌"}
              </Cell>
              <Cell w={columns.gap} />
              <Fill>
                <span className="text-dim">reply to </span>
                {thread.from.name}
                <span className="text-dim"> · {reply.to.join(", ")}</span>
              </Fill>
              <Cell w={margin} />
            </Row>
            <Blank />
            <Body
              composer={composer}
              at={margin + columns.mark + columns.gap}
            />
          </>
        )}
        <Blank n={2} />
      </div>
    </Screen>
  )
}
