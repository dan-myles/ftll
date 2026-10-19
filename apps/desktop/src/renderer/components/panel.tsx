import type { CSSProperties, ReactNode } from "react"

import { Cell, Fill, Row } from "#desktop/renderer/components/row.tsx"
import { palette } from "#desktop/renderer/lib/columns.ts"
import { cx } from "#desktop/renderer/lib/cx.ts"

/**
 * A floating box on the grid: the palette and the `:` completions. It is the
 * one place the design draws an outline, inset so the grid underneath keeps
 * its rows.
 */
export function Panel({
  style,
  className,
  children,
}: {
  style: CSSProperties
  className?: string
  children: ReactNode
}) {
  return (
    <div
      className={cx(
        "fixed z-10 overflow-hidden bg-raise outline-1 -outline-offset-1 outline-faint",
        className,
      )}
      style={style}
    >
      {children}
    </div>
  )
}

/** A choice inside a panel, with its key or time on the right; the cursor row is marked as in the inbox. */
export function Pick({
  selected,
  right,
  onClick,
  children,
}: {
  selected: boolean
  right?: string
  onClick?: () => void
  children: ReactNode
}) {
  return (
    <Row
      aria-current={selected || undefined}
      onClick={onClick}
      className={cx(selected && "bg-sel")}
    >
      <Cell w={1} />
      <Cell w={1} className="text-accent">
        {selected && "▌"}
      </Cell>
      <Cell w={1} />
      <Fill>{children}</Fill>
      <Cell w={2} />
      <Cell w={palette.key} right className="text-dim">
        {right}
      </Cell>
      <Cell w={2} />
    </Row>
  )
}
