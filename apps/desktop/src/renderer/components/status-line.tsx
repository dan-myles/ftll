import { useSuspenseQuery } from "@tanstack/react-query"

import { Cell, Fill, Row } from "#desktop/renderer/components/row.tsx"
import { query } from "#desktop/renderer/lib/bridge.ts"
import { status } from "#desktop/renderer/lib/columns.ts"
import { cx } from "#desktop/renderer/lib/cx.ts"
import { useMode } from "#desktop/renderer/lib/mode.ts"
import { hour } from "#desktop/renderer/lib/when.ts"

/** The mode cell's three letters. */
const names = { normal: "NOR", insert: "INS", command: "CMD" } as const

/**
 * Row 35: the mode, where you are, what is there, how sync stands, and the
 * position. Nothing in it is coloured except the insert-mode cell, and an
 * error is reverse video rather than a colour.
 */
export function StatusLine({
  where,
  info,
  pos,
}: {
  where: string
  info?: string
  pos?: string
}) {
  const mode = useMode()
  const { data: account } = useSuspenseQuery(query("account.get"))
  const { data: sync } = useSuspenseQuery(query("sync.status"))

  const waiting =
    sync.pending > 0 &&
    `${sync.pending} ${sync.pending === 1 ? "change" : "changes"} waiting`

  function state() {
    if (!account) {
      return
    }
    if (account.kind === "sample") {
      return "sample"
    }
    if (sync.state === "error") {
      return (
        <>
          <span className="bg-bright text-bg"> error </span>{" "}
          {sync.message ?? "sync failed"} · :signin
        </>
      )
    }
    if (sync.state === "syncing") {
      return "syncing"
    }
    if (sync.state === "offline") {
      return "offline"
    }
    if (sync.at) {
      return `synced ${hour(sync.at)}`
    }
    return "connecting"
  }

  return (
    <Row className="bg-raise">
      <Cell w={1} />
      <Cell
        w={status.mode}
        className={cx(
          "font-semibold",
          mode === "insert" ? "bg-accent text-on-accent" : "text-bright",
        )}
      >
        {` ${names[mode]} `}
      </Cell>
      <Cell w={2} />
      <span className="shrink-0 pr-[3ch]">{where}</span>
      {info && <span className="shrink-0 pr-[3ch] text-dim">{info}</span>}
      <Fill />
      <span className="shrink-0 pr-[3ch] text-dim">{state()}</span>
      {waiting && <span className="shrink-0 pr-[3ch] text-dim">{waiting}</span>}
      <Cell w={status.pos} right>
        {pos}
      </Cell>
      <Cell w={2} />
    </Row>
  )
}
