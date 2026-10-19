import type { Input } from "#desktop/renderer/components/field.tsx"
import type { KeyboardEvent } from "react"

import { useState } from "react"

import { Field } from "#desktop/renderer/components/field.tsx"
import { Panel, Pick } from "#desktop/renderer/components/panel.tsx"
import {
  Cell,
  Fill,
  Hint,
  Hints,
  Row,
} from "#desktop/renderer/components/row.tsx"
import { usePending } from "#desktop/renderer/hooks/use-keys.ts"
import { fuzzy, order } from "#desktop/renderer/lib/fuzzy.ts"
import { answer, say, useLine } from "#desktop/renderer/lib/undo.ts"

/** Something `:` can run, by name, with the key that does the same. */
export interface Command {
  name: string
  key?: string
  run: (argument: string) => void
}

/** The ticks a send's countdown drains, one a second. */
const ticks = [1, 2, 3, 4, 5]

/** How many completions the `:` line offers at once. */
const limit = 8

/**
 * Row 36: the `:` or `/` being typed, the hint for a pending key, a
 * question, what just happened and how to undo it, or the keys that work
 * in insert mode, in that order of priority.
 */
export function CommandLine({
  command,
  onCommand,
  onClose,
  commands,
  search,
  hints,
}: {
  /** The `:` line's text while it is open. */
  command: string | undefined
  onCommand: (text: string) => void
  onClose: () => void
  commands: Command[]
  search?: {
    query: string | undefined
    onQuery: (query?: string) => void
    count: string
  }
  hints?: { key: string; label: string }[]
}) {
  const pending = usePending()
  const line = useLine()
  const [index, setIndex] = useState(0)

  const typed = command?.trim().split(/\s+/u)[0] ?? ""
  const matches = order(
    commands.flatMap((each) => {
      const match = fuzzy(typed, each.name)
      return match ? [{ each, match }] : []
    }),
    (found) => found.match.score,
  )
    .slice(0, limit)
    .map((found) => found.each)
  const chosen = matches[Math.min(index, matches.length - 1)]

  function run() {
    const [name = "", ...rest] = command?.trim().split(/\s+/u) ?? []
    const exact = commands.find((each) => each.name === name) ?? chosen
    onClose()
    if (!exact) {
      say({ verb: `not a command: ${name}`, error: true })
      return
    }
    exact.run(rest.join(" "))
  }

  function keys(event: KeyboardEvent) {
    const held = event.ctrlKey || event.metaKey
    if (event.key === "Escape") {
      onClose()
      return
    }
    if (event.key === "Enter") {
      event.preventDefault()
      run()
      return
    }
    if (event.key === "Tab" && chosen) {
      event.preventDefault()
      onCommand(`${chosen.name} `)
      return
    }
    if (event.key === "ArrowDown" || (held && event.key === "n")) {
      event.preventDefault()
      setIndex((at) => Math.min(matches.length - 1, at + 1))
      return
    }
    if (event.key === "ArrowUp" || (held && event.key === "p")) {
      event.preventDefault()
      setIndex((at) => Math.max(0, at - 1))
    }
  }

  /** Enter in the `/` line keeps the search and leaves insert mode; Escape drops it. */
  function searching(event: KeyboardEvent<Input>) {
    if (event.key === "Escape") {
      search?.onQuery()
      return
    }
    if (event.key === "Enter") {
      event.preventDefault()
      event.currentTarget.blur()
    }
  }

  function content() {
    if (command !== undefined) {
      return (
        <>
          <Fill className="flex">
            <span className="text-bright">:</span>
            <Field
              label="Command"
              value={command}
              onChange={(text) => {
                setIndex(0)
                onCommand(text)
              }}
              onKeyDown={keys}
              mode="command"
              autoFocus
              className="flex-1"
            />
          </Fill>
          {matches.length > 0 && (
            <Panel
              style={{
                left: "2ch",
                bottom: "44px",
                width: "60ch",
                height: `${matches.length * 22}px`,
              }}
            >
              {matches.map((each) => (
                <Pick
                  key={each.name}
                  selected={each === chosen}
                  right={each.key}
                  onClick={() => {
                    onClose()
                    each.run("")
                  }}
                >
                  <span className={each === chosen ? "text-bright" : ""}>
                    {each.name}
                  </span>
                </Pick>
              ))}
            </Panel>
          )}
        </>
      )
    }
    if (search?.query !== undefined) {
      return (
        <>
          <Fill className="flex">
            <span className="text-bright">/</span>
            <Field
              label="Search"
              value={search.query}
              onChange={(text) => search.onQuery(text)}
              onKeyDown={searching}
              mode="command"
              autoFocus
              className="flex-1"
            />
          </Fill>
          <span className="text-dim">{search.count}</span>
        </>
      )
    }
    if (pending) {
      return (
        <Fill>
          <span className="text-bright">{pending.prefix}</span>
          {"   "}
          <Hints hints={pending.hints} />
        </Fill>
      )
    }
    if (line.question) {
      return (
        <Fill>
          {line.question.text} <Hint keys="y" label="" />
          <span className="text-dim">/</span>
          <Hint keys="n" label="" />
        </Fill>
      )
    }
    if (line.toast) {
      const { toast } = line
      return (
        <>
          <Fill>
            {toast.error ? (
              <>
                <span className="bg-bright text-bg"> error </span>
                <span className="text-dim"> {toast.verb}</span>
              </>
            ) : (
              <>
                <span className="text-dim">{toast.verb}</span>
                {toast.object && `  ${toast.object}`}
                {toast.context && (
                  <span className="text-dim"> {toast.context}</span>
                )}
              </>
            )}
          </Fill>
          {toast.undo && (
            <span>
              <Hint keys="z" label="undo" />
              {toast.until && (
                <>
                  {"   "}
                  {ticks.map((tick) => (
                    <span
                      key={tick}
                      className={
                        tick <= line.left
                          ? "text-fg transition-colors duration-200"
                          : "text-faint transition-colors duration-200"
                      }
                    >
                      {tick <= line.left ? "▮" : "▯"}
                    </span>
                  ))}
                  <span className="text-dim">{`  ${line.left}s`}</span>
                </>
              )}
            </span>
          )}
        </>
      )
    }
    if (hints) {
      return (
        <Fill>
          <Hints hints={hints} />
        </Fill>
      )
    }
    if (Number(localStorage.getItem("launches")) <= 5) {
      return (
        <Fill>
          <Hint keys="?" label="keys" />
        </Fill>
      )
    }
    return <Fill />
  }

  return (
    <Row
      onClick={() => {
        if (line.question) {
          answer(false)
        }
      }}
    >
      <Cell w={2} />
      {content()}
      <Cell w={2} />
    </Row>
  )
}
