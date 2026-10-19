import type { Command } from "#desktop/renderer/components/command-line.tsx"
import type { Thread } from "#desktop/shared/ipc.ts"
import type { KeyboardEvent } from "react"

import { useSuspenseQuery } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import { useState } from "react"

import { Field } from "#desktop/renderer/components/field.tsx"
import { Panel, Pick } from "#desktop/renderer/components/panel.tsx"
import { Blank, Cell, Fill, Row } from "#desktop/renderer/components/row.tsx"
import { useChange } from "#desktop/renderer/hooks/use-change.ts"
import { query } from "#desktop/renderer/lib/bridge.ts"
import { palette } from "#desktop/renderer/lib/columns.ts"
import { cx } from "#desktop/renderer/lib/cx.ts"
import { fuzzy, order, runs } from "#desktop/renderer/lib/fuzzy.ts"
import { when } from "#desktop/renderer/lib/when.ts"

/** The commands run most recently, first; an empty query lists them. */
let recent: string[] = []

/** How many commands the panel shows while a query narrows them. */
const some = 4

/** How many commands the panel shows with no query. */
const many = 10

/** The rows the panel spends on its prompt and headings. */
const chrome = 5

/** The columns a thread's sender takes before its subject. */
const sender = 16

/** Where a command stands in the recent list; unused ones come after. */
function place(name: string) {
  const at = recent.indexOf(name)
  return at === -1 ? recent.length : at
}

/** Text with the letters a query hit set bright. */
function Lit({ text, hits }: { text: string; hits: number[] }) {
  return runs(text, hits).map((run) => (
    <span
      key={run.start}
      className={cx(run.hit && "font-semibold text-bright")}
    >
      {run.text}
    </span>
  ))
}

/** A row of the panel: a command, or a thread to open. */
interface Item {
  key: string
  hits: number[]
  right: string | undefined
  run: () => void
  command?: Command
  thread?: Thread
}

/**
 * The command palette: a panel over the list with the screen's commands and
 * the inbox's threads, narrowed as you type.
 *
 * @remarks
 * Choosing a thread opens it and marks it read, as opening it from the
 * inbox does. With nothing typed the panel lists the commands used most
 * recently, then the split's threads.
 */
export function Palette({
  commands,
  split,
  onClose,
}: {
  commands: Command[]
  split: "important" | "other"
  onClose: () => void
}) {
  const navigate = useNavigate()
  const change = useChange()
  const { data: threads } = useSuspenseQuery(query("threads.list"))
  const [text, setText] = useState("")
  const [index, setIndex] = useState(0)

  const found: Item[] = (
    text
      ? order(
          commands.flatMap((each) => {
            const match = fuzzy(text, each.name)
            return match ? [{ each, hits: match.hits, score: match.score }] : []
          }),
          (scored) => scored.score,
        ).slice(0, some)
      : order(commands, (each) => place(each.name))
          .slice(0, many)
          .map((each) => ({ each, hits: [], score: 0 }))
  ).map(({ each, hits }) => ({
    key: each.name,
    hits,
    right: each.key,
    run: () => {
      recent = [each.name, ...recent.filter((name) => name !== each.name)]
      each.run("")
    },
    command: each,
  }))

  const room = Math.max(0, palette.rows - chrome - found.length)
  const listed: Item[] = order(
    threads
      .filter((thread) => text || thread.split === split)
      .flatMap((thread) => {
        const match = fuzzy(text, `${thread.from.name} ${thread.subject}`)
        return match ? [{ thread, hits: match.hits, score: match.score }] : []
      }),
    (scored) => scored.score,
  )
    .slice(0, room)
    .map(({ thread, hits }) => ({
      key: thread.id,
      hits,
      right: when(thread.at),
      run: () => {
        change.mutate({ id: thread.id, unread: false })
        void navigate({
          to: "/thread/$id",
          params: { id: thread.id },
          search: { split: thread.split },
        })
      },
      thread,
    }))

  const items = [...found, ...listed]
  const chosen = items[Math.min(index, items.length - 1)]

  function choose(item: Item | undefined) {
    onClose()
    item?.run()
  }

  function keys(event: KeyboardEvent) {
    const held = event.ctrlKey || event.metaKey
    if (event.key === "Escape") {
      onClose()
      return
    }
    if (event.key === "Enter") {
      event.preventDefault()
      choose(chosen)
      return
    }
    if (event.key === "ArrowDown" || (held && event.key === "n")) {
      event.preventDefault()
      setIndex((at) => Math.min(items.length - 1, at + 1))
      return
    }
    if (event.key === "ArrowUp" || (held && event.key === "p")) {
      event.preventDefault()
      setIndex((at) => Math.max(0, at - 1))
    }
  }

  function row(item: Item) {
    const { command, thread } = item
    if (command) {
      return (
        <span className={item === chosen ? "text-bright" : ""}>
          <Lit text={command.name} hits={item.hits} />
        </span>
      )
    }
    if (!thread) {
      return
    }
    const cut = thread.from.name.length + 1
    return (
      <>
        <span className={item === chosen ? "text-bright" : ""}>
          <Lit
            text={thread.from.name.slice(0, sender - 2).padEnd(sender)}
            hits={item.hits}
          />
        </span>
        <span className="text-dim">
          <Lit
            text={thread.subject}
            hits={item.hits.map((hit) => hit - cut).filter((hit) => hit >= 0)}
          />
        </span>
      </>
    )
  }

  return (
    <Panel
      style={{
        left: `${palette.left}ch`,
        top: `calc(6px + 22px * 5)`,
        width: `${palette.width}ch`,
        height: `${palette.rows * 22}px`,
      }}
    >
      <Blank />
      <Row>
        <Cell w={3} />
        <Cell w={2} className="text-dim">
          ›
        </Cell>
        <Fill className="flex">
          <Field
            label="Palette"
            value={text}
            onChange={(next) => {
              setIndex(0)
              setText(next)
            }}
            onKeyDown={keys}
            mode="normal"
            autoFocus
            className="flex-1"
          />
        </Fill>
        <Cell w={palette.key + 2} />
      </Row>
      <Blank />
      {found.length > 0 && (
        <Row>
          <Cell w={3} />
          <Fill className="text-dim">commands</Fill>
        </Row>
      )}
      {found.map((item) => (
        <Pick
          key={item.key}
          selected={item === chosen}
          right={item.right}
          onClick={() => choose(item)}
        >
          {row(item)}
        </Pick>
      ))}
      {listed.length > 0 && (
        <>
          {found.length > 0 && <Blank />}
          <Row>
            <Cell w={3} />
            <Fill className="text-dim">threads</Fill>
          </Row>
        </>
      )}
      {listed.map((item) => (
        <Pick
          key={item.key}
          selected={item === chosen}
          right={item.right}
          onClick={() => choose(item)}
        >
          {row(item)}
        </Pick>
      ))}
    </Panel>
  )
}
