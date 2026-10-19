import type { Command } from "#desktop/renderer/components/command-line.tsx"
import type { Bindings } from "#desktop/renderer/hooks/use-keys.ts"
import type { ReactNode } from "react"

import {
  useMutation,
  useQueryClient,
  useSuspenseQuery,
} from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import { useState } from "react"

import { CommandLine } from "#desktop/renderer/components/command-line.tsx"
import { Palette } from "#desktop/renderer/components/palette.tsx"
import { StatusLine } from "#desktop/renderer/components/status-line.tsx"
import { useKeys } from "#desktop/renderer/hooks/use-keys.ts"
import { bridge, query } from "#desktop/renderer/lib/bridge.ts"
import { cx } from "#desktop/renderer/lib/cx.ts"
import { choose, themes } from "#desktop/renderer/lib/theme.ts"
import { answer, redo, say, undo, useLine } from "#desktop/renderer/lib/undo.ts"

/** What a screen binds when it binds nothing. */
const none: Bindings = {}
const nothing: Command[] = []

/** The keys the command line lists while the palette is open. */
const browsing = [
  { key: "Enter", label: "run" },
  { key: "C-n C-p", label: "move" },
  { key: "Esc", label: "close" },
]

/**
 * A screen's frame: its content over the statusline and the command line,
 * with its keys and `:` commands bound alongside the ones every screen has.
 *
 * @remarks
 * The screen passes what it knows: where it is, what is there, the position,
 * its keys, its commands, and for the inbox its search. This adds `:`, `/`,
 * `?`, the palette, undo and the account commands, answers a pending
 * question with `y` or `n`, and fades the content while the palette is up.
 */
export function Screen({
  where,
  info,
  pos,
  hints,
  keys = none,
  commands = nothing,
  search,
  split = "important",
  children,
}: {
  where: string
  info?: string
  pos?: string
  hints?: { key: string; label: string }[]
  keys?: Bindings
  commands?: Command[]
  search?: {
    query: string | undefined
    onQuery: (query?: string) => void
    count: string
  }
  split?: "important" | "other"
  children: ReactNode
}) {
  const navigate = useNavigate()
  const client = useQueryClient()
  const line = useLine()
  const { data: account } = useSuspenseQuery(query("account.get"))
  const [command, setCommand] = useState<string>()
  const [palette, setPalette] = useState(false)
  const sync = useMutation({ mutationFn: () => bridge.invoke("sync.now") })
  const disconnect = useMutation({
    mutationFn: () => bridge.invoke("account.disconnect"),
    onSuccess: async () => {
      client.setQueryData(query("account.get").queryKey, null)
      await navigate({ to: "/connect" })
    },
  })

  const shared: Command[] = [
    { name: "undo", key: "z", run: undo },
    { name: "redo", run: redo },
    {
      name: "keys",
      key: "?",
      run: () => {
        void navigate({ to: "/keys" })
      },
    },
    { name: "palette", key: "Space", run: () => setPalette(true) },
    {
      name: "theme",
      run: (argument) => {
        const theme = themes.find((each) => each === argument)
        if (!theme) {
          say({ verb: `theme dark, light or system`, error: true })
          return
        }
        choose(theme)
      },
    },
    ...(account?.kind === "imap"
      ? [
          { name: "sync", run: () => sync.mutate() },
          { name: "signout", run: () => disconnect.mutate() },
        ]
      : []),
    {
      name: "signin",
      run: () => {
        void navigate({ to: "/connect" })
      },
    },
    {
      name: "switch",
      run: () => {
        void navigate({ to: "/connect" })
      },
    },
    { name: "q", key: "q", run: () => setPalette(false) },
    { name: "qa", run: () => window.close() },
  ]
  const all = [
    ...commands,
    ...shared.filter((each) => !commands.some((own) => own.name === each.name)),
  ]

  const bindings: Bindings = {
    ":": () => setCommand(""),
    "?": () => {
      void navigate({ to: "/keys" })
    },
    z: undo,
    ...(account && {
      Space: () => setPalette(true),
      "C-k": () => setPalette(true),
    }),
    ...(search && { "/": () => search.onQuery("") }),
    ...keys,
    ...(palette && {
      Escape: () => setPalette(false),
      q: () => setPalette(false),
    }),
    ...(line.question && {
      y: () => answer(true),
      n: () => answer(false),
      Escape: () => answer(false),
    }),
  }
  const ref = useKeys(bindings)

  return (
    <main ref={ref} className="flex min-h-0 flex-1 flex-col">
      <div
        className={cx(
          "flex min-h-0 flex-1 flex-col transition-opacity duration-[120ms]",
          palette && "opacity-35",
        )}
      >
        {children}
      </div>
      <StatusLine where={where} info={info} pos={pos} />
      <CommandLine
        command={command}
        onCommand={setCommand}
        onClose={() => setCommand(undefined)}
        commands={all}
        search={search}
        hints={palette ? browsing : hints}
      />
      {palette && (
        <Palette
          commands={all}
          split={split}
          onClose={() => setPalette(false)}
        />
      )}
    </main>
  )
}
