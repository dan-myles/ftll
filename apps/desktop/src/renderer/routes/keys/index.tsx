import { createFileRoute, useRouter } from "@tanstack/react-router"

import { Blank, Cell, Fill, Row } from "#desktop/renderer/components/row.tsx"
import { Screen } from "#desktop/renderer/components/screen.tsx"
import { margin } from "#desktop/renderer/lib/columns.ts"

export const Route = createFileRoute("/keys/")({
  component: Keys,
})

/** The width of each of the three columns. */
const column = 46

/** A section: its title, then keys and what they do. */
type Section = [string, [string, string][]]

const sections: Section[][] = [
  [
    [
      "move",
      [
        ["j k", "down · up"],
        ["gg G", "first · last"],
        ["C-d C-u", "half page"],
        ["Tab S-Tab", "next · previous split"],
        ["gi go", "important · other"],
        ["/ n N", "search · next · previous"],
        ["Esc", "clear search · marks"],
      ],
    ],
    [
      "thread",
      [
        ["Enter l", "open · fold"],
        ["h Esc q", "back to list"],
        ["J K", "next · previous thread"],
        ["za", "fold · unfold message"],
        ["zR zM", "unfold · fold all"],
        ["gx", "open link in message"],
        ["r R", "reply · reply all"],
      ],
    ],
    [
      "act",
      [
        ["e", "done — archive"],
        ["s", "star"],
        ["u", "toggle unread"],
        ["x", "mark, then act on marks"],
        ["z", "undo last action"],
        [":redo", "redo"],
        ["c", "compose"],
      ],
    ],
  ],
  [
    [
      "compose",
      [
        ["Esc", "back to normal"],
        ["Tab S-Tab", "next · previous field"],
        ["C-Enter", "send"],
        ["ZZ ZQ", "send · discard (normal)"],
        ["i a", "insert · append (normal)"],
      ],
    ],
    [
      "command",
      [
        [":", "command line"],
        ["⌘K Space", "palette: commands + threads"],
        ["?", "this screen"],
        ["q :q", "close · quit"],
        [":search x", "from: label: is:unread"],
      ],
    ],
    [
      "account",
      [
        [":sync", "sync now"],
        [":signout", "sign out"],
        [":switch", "switch account"],
        [":theme", "dark · light · system"],
        [":qa", "quit the app"],
      ],
    ],
  ],
]

/** The three columns' names, for their keys. */
const columns = ["left", "middle", "right"]

/** One row across the three columns. */
function Across({ cells }: { cells: React.ReactNode[] }) {
  return (
    <Row>
      <Cell w={margin} />
      {cells.map((cell, at) => (
        <Cell key={columns[at]} w={column + (at < 2 ? 2 : 0)}>
          {cell}
        </Cell>
      ))}
    </Row>
  )
}

/**
 * The keys, on a screen of their own in place of the list: three columns of
 * sections, keys bright and what they do dim. `?`, Escape or `q` closes it.
 */
function Keys() {
  const router = useRouter()

  function close() {
    router.history.back()
  }

  return (
    <Screen
      where="keys"
      keys={{ "?": close, Escape: close, q: close }}
      commands={[{ name: "q", key: "q", run: close }]}
    >
      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
        <Blank n={2} />
        <Row>
          <Cell w={margin} />
          <Fill className="font-semibold text-bright">Keys</Fill>
          <Cell w={30} right className="text-dim">
            ? or Esc to close
          </Cell>
          <Cell w={margin} />
        </Row>
        <Blank n={2} />
        {sections.map((band) => (
          <div key={band[0]?.[0]} className="flex shrink-0 flex-col">
            <Across
              cells={band.map(([title]) => (
                <span key={title} className="text-fg">
                  {title}
                </span>
              ))}
            />
            {Array.from(
              { length: Math.max(...band.map(([, rows]) => rows.length)) },
              (_, line) => (
                <Across
                  key={band[0]?.[1][line]?.[0] ?? line}
                  cells={band.map(([, rows]) => {
                    const row = rows[line]
                    return (
                      row && (
                        <>
                          <span className="text-bright">
                            {row[0].padEnd(10)}
                          </span>
                          <span className="text-dim">{row[1]}</span>
                        </>
                      )
                    )
                  })}
                />
              ),
            )}
            <Blank n={2} />
          </div>
        ))}
        <Row>
          <Cell w={margin} />
          <Fill className="text-dim">
            Keys are shown with vim notation: C- is Ctrl, S- is Shift.
            Two-letter keys are typed in sequence; a hint appears after the
            first.
          </Fill>
        </Row>
        <Row>
          <Cell w={margin} />
          <Fill className="text-dim">
            Every key has a command: <span className="text-fg">:archive</span>,{" "}
            <span className="text-fg">:star</span>,{" "}
            <span className="text-fg">:compose priya@ramanlegal.com</span>.
            Press <span className="text-fg">:</span> and type to see them.
          </Fill>
        </Row>
      </div>
    </Screen>
  )
}
