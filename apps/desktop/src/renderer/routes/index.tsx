import type { Command } from "#desktop/renderer/components/command-line.tsx"
import type { Bindings } from "#desktop/renderer/hooks/use-keys.ts"
import type { Draft, Thread } from "#desktop/shared/ipc.ts"

import { useSuspenseQuery } from "@tanstack/react-query"
import { createFileRoute } from "@tanstack/react-router"
import { useState } from "react"
import { z } from "zod"

import { Compose } from "#desktop/renderer/components/composer.tsx"
import { Blank, Cell, Fill, Row } from "#desktop/renderer/components/row.tsx"
import { Screen } from "#desktop/renderer/components/screen.tsx"
import { useChange } from "#desktop/renderer/hooks/use-change.ts"
import { useComposer } from "#desktop/renderer/hooks/use-composer.ts"
import { useSend } from "#desktop/renderer/hooks/use-send.ts"
import { query } from "#desktop/renderer/lib/bridge.ts"
import { margin } from "#desktop/renderer/lib/columns.ts"
import { act, say } from "#desktop/renderer/lib/undo.ts"
import { bucket } from "#desktop/renderer/lib/when.ts"
import { splits } from "#desktop/shared/ipc.ts"

import { Header } from "./-components/header.tsx"
import { InboxZero } from "./-components/inbox-zero.tsx"
import { ThreadRow } from "./-components/thread-row.tsx"

export const Route = createFileRoute("/")({
  validateSearch: z.object({
    split: z.enum(splits).optional(),
    selected: z.string().optional(),
  }),
  loader: async ({ context: { queryClient } }) => {
    await queryClient.query({ ...query("threads.list"), staleTime: "static" })
  },
  component: Inbox,
})

type Split = (typeof splits)[number]

const names: Record<Split, string> = { important: "Important", other: "Other" }

/**
 * Whether a thread answers a search: every term must match, as text in the
 * sender, subject or preview, or as `from:`, `label:`, `is:unread` or
 * `is:starred`.
 */
function matches(search: string, thread: Thread) {
  const sender = `${thread.from.name} ${thread.from.email}`.toLowerCase()
  const all = `${sender} ${thread.subject} ${thread.snippet}`.toLowerCase()
  return search
    .toLowerCase()
    .split(/\s+/u)
    .filter(Boolean)
    .every((term) => {
      if (term === "is:unread") {
        return thread.unread
      }
      if (term === "is:starred") {
        return thread.starred
      }
      if (term.startsWith("from:")) {
        return sender.includes(term.slice(5))
      }
      if (term.startsWith("label:")) {
        return thread.label?.toLowerCase().includes(term.slice(6)) ?? false
      }
      return all.includes(term)
    })
}

/**
 * The inbox: one split at a time, driven from the keyboard. The cursor row
 * is the one every key acts on; returning from a thread puts the cursor on
 * the thread just read. Marks (`x`) let one action take several threads.
 */
function Inbox() {
  const search = Route.useSearch()
  const split = search.split ?? "important"
  const navigate = Route.useNavigate()
  const { data: account } = useSuspenseQuery(query("account.get"))
  const { data: threads } = useSuspenseQuery(query("threads.list"))
  const change = useChange()
  const [selected, setSelected] = useState(search.selected)
  const [marks, setMarks] = useState<Set<string>>(() => new Set())
  const [find, setFind] = useState<string>()
  const [draft, setDraft] = useState<Draft>()
  const send = useSend(setDraft)
  const composer = useComposer({
    initial: draft,
    onSend: (sent) => {
      setDraft(undefined)
      send(sent, sent.to[0] ?? "")
    },
    onClose: () => setDraft(undefined),
  })

  const mine = threads.filter((thread) => thread.split === split)
  const visible = find ? mine.filter((thread) => matches(find, thread)) : mine
  const index = Math.max(
    0,
    visible.findIndex((thread) => thread.id === selected),
  )
  const current = visible[index]
  const counts = {
    important: threads.filter((thread) => thread.split === "important").length,
    other: threads.filter((thread) => thread.split === "other").length,
  }
  const unread = mine.filter((thread) => thread.unread).length
  const next = splits[(splits.indexOf(split) + 1) % splits.length] ?? split

  // The split, in runs by day: today, yesterday, last week, older.
  const groups: { name: string; threads: Thread[] }[] = []
  for (const thread of visible) {
    const name = bucket(thread.at)
    const last = groups.at(-1)
    if (last?.name === name) {
      last.threads.push(thread)
      continue
    }
    groups.push({ name, threads: [thread] })
  }

  function jump(to: number) {
    setSelected(visible[Math.min(visible.length - 1, Math.max(0, to))]?.id)
  }

  function move(step: number) {
    jump(index + step)
  }

  /** Half the rows on screen, for `C-d` and `C-u`. */
  const half = Math.max(1, Math.floor((window.innerHeight - 50) / 44))

  function open(thread: Thread | undefined, reply?: boolean) {
    if (!thread) {
      return
    }
    if (thread.unread) {
      change.mutate({ id: thread.id, unread: false })
      act(
        {
          toast: { verb: "read", object: thread.subject },
          undo: () => change.mutate({ id: thread.id, unread: true }),
          redo: () => change.mutate({ id: thread.id, unread: false }),
        },
        { quiet: true },
      )
    }
    void navigate({
      to: "/thread/$id",
      params: { id: thread.id },
      search: { split, ...(reply && { reply: true }) },
    })
  }

  /** Archives the marked threads, or the one under the cursor. */
  function done() {
    const chosen = visible.filter((thread) =>
      marks.size > 0 ? marks.has(thread.id) : thread.id === current?.id,
    )
    const one = chosen.length === 1 ? chosen[0] : undefined
    if (chosen.length === 0) {
      return
    }
    const ids = new Set(chosen.map((thread) => thread.id))
    const rest = visible.filter((thread) => !ids.has(thread.id))

    setSelected((rest[index] ?? rest[index - 1] ?? rest.at(-1))?.id)
    setMarks(new Set())
    const apply = (value: boolean) => {
      for (const id of ids) {
        change.mutate({ id, done: value })
      }
    }
    apply(true)
    act({
      toast: {
        verb: "done",
        object: one ? one.subject : `${chosen.length} threads`,
        context: one ? `· ${one.from.name}` : undefined,
      },
      undo: () => {
        apply(false)
        setSelected(chosen[0]?.id)
      },
      redo: () => apply(true),
    })
  }

  function star() {
    if (current) {
      change.mutate({ id: current.id, starred: !current.starred })
    }
  }

  function toggle(value?: boolean) {
    if (current) {
      change.mutate({ id: current.id, unread: value ?? !current.unread })
    }
  }

  function mark() {
    if (!current) {
      return
    }
    const { id } = current
    setMarks((before) => {
      const after = new Set(before)
      if (after.has(id)) {
        after.delete(id)
        return after
      }
      return after.add(id)
    })
    move(1)
  }

  function clear() {
    setFind(undefined)
    setMarks(new Set())
  }

  function go(target: Split) {
    setSelected(undefined)
    clear()
    void navigate({ search: { split: target } })
  }

  function cycle(step: number) {
    go(
      splits[(splits.indexOf(split) + step + splits.length) % splits.length] ??
        split,
    )
  }

  const keys: Bindings = {
    j: () => move(1),
    ArrowDown: () => move(1),
    k: () => move(-1),
    ArrowUp: () => move(-1),
    "g g": () => jump(0),
    G: () => jump(visible.length - 1),
    "C-d": () => move(half),
    "C-u": () => move(-half),
    Enter: () => open(current),
    l: () => open(current),
    Tab: () => cycle(1),
    "S-Tab": () => cycle(-1),
    "g i": () => go("important"),
    "g o": () => go("other"),
    e: done,
    s: star,
    u: () => toggle(),
    x: mark,
    r: () => open(current, true),
    c: () => setDraft({ to: [], subject: "", body: "" }),
    n: () => move(1),
    N: () => move(-1),
    Escape: clear,
  }

  const commands: Command[] = [
    { name: "archive", key: "e", run: done },
    { name: "star", key: "s", run: star },
    { name: "unread", key: "u", run: () => toggle(true) },
    { name: "read", run: () => toggle(false) },
    {
      name: "mark",
      key: "x",
      run: (argument) =>
        argument === "all"
          ? setMarks(new Set(visible.map((thread) => thread.id)))
          : mark(),
    },
    { name: "unmark", run: () => setMarks(new Set()) },
    { name: "open", key: "Enter", run: () => open(current) },
    { name: "reply", key: "r", run: () => open(current, true) },
    {
      name: "compose",
      key: "c",
      run: (argument) =>
        setDraft({ to: argument ? [argument] : [], subject: "", body: "" }),
    },
    { name: "important", key: "gi", run: () => go("important") },
    { name: "other", key: "go", run: () => go("other") },
    {
      name: "search",
      key: "/",
      run: (argument) => {
        if (!argument) {
          say({ verb: "search what?", error: true })
          return
        }
        setFind(argument)
      },
    },
    { name: "clear", key: "Esc", run: clear },
  ]

  if (composer.open) {
    return (
      <Screen
        where="compose"
        hints={composer.hints}
        keys={composer.keys}
        commands={composer.commands}
        split={split}
      >
        <Compose
          composer={composer}
          back={split}
          onBack={() => setDraft(undefined)}
        />
      </Screen>
    )
  }

  return (
    <Screen
      where={find === undefined ? split : `search "${find}"`}
      info={
        marks.size > 0
          ? `${marks.size} marked`
          : `${unread ? `${unread} unread · ` : ""}${visible.length} threads`
      }
      pos={current ? `${index + 1}/${visible.length}` : "—"}
      keys={keys}
      commands={commands}
      split={split}
      search={{
        query: find,
        onQuery: setFind,
        count: `${visible.length} of ${mine.length}`,
      }}
    >
      <Header
        split={split}
        counts={counts}
        account={account?.email ?? ""}
        onSplit={go}
      />
      {visible.length === 0 ? (
        <InboxZero name={names[split]} next={next} />
      ) : (
        <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
          {groups.map((group, at) => (
            <section key={group.name} aria-label={group.name}>
              {at > 0 && <Blank />}
              <Row>
                <Cell w={margin} />
                <Fill className="text-dim">{group.name}</Fill>
              </Row>
              {group.threads.map((thread) => (
                <ThreadRow
                  key={thread.id}
                  thread={thread}
                  selected={thread.id === current?.id}
                  marked={marks.has(thread.id)}
                  onOpen={() => open(thread)}
                />
              ))}
            </section>
          ))}
          <Blank n={2} />
        </div>
      )}
    </Screen>
  )
}
