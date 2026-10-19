import type { ComponentProps, ReactNode } from "react"

import { cx } from "#desktop/renderer/lib/cx.ts"

/**
 * One row of the grid: 22px tall, never wrapping, holding fixed `Cell`s and
 * at most one elastic `Fill`.
 */
export function Row({ className, ...rest }: ComponentProps<"div">) {
  return (
    <div
      {...rest}
      className={cx(
        "flex h-row shrink-0 overflow-hidden leading-row whitespace-pre",
        className,
      )}
    />
  )
}

/** A fixed cell of `w` columns; `right` aligns its text to the end. */
export function Cell({
  w,
  right,
  className,
  children,
}: {
  w: number
  right?: boolean
  className?: string
  children?: ReactNode
}) {
  return (
    <span
      className={cx(
        "shrink-0 overflow-hidden text-ellipsis",
        right && "text-right",
        className,
      )}
      style={{ width: `${w}ch` }}
    >
      {children}
    </span>
  )
}

/** The one cell in a row that takes the remaining width, ending in an ellipsis. */
export function Fill({
  className,
  children,
}: {
  className?: string
  children?: ReactNode
}) {
  return (
    <span
      className={cx("min-w-0 flex-1 overflow-hidden text-ellipsis", className)}
    >
      {children}
    </span>
  )
}

/** `n` empty rows, to keep what follows on the grid. */
export function Blank({ n = 1 }: { n?: number }) {
  return <div className="shrink-0" style={{ height: `${n * 22}px` }} />
}

/** A key and what it does, as a hint prints them: the key bright, the label dim. */
export function Hint({ keys, label }: { keys: string; label: string }) {
  return (
    <>
      <span className="text-bright">{keys}</span>
      {label && <span className="text-dim"> {label}</span>}
    </>
  )
}

/** Hints side by side, three columns apart. */
export function Hints({ hints }: { hints: { key: string; label: string }[] }) {
  return hints.map((hint, index) => (
    <span key={hint.key}>
      {index > 0 && "   "}
      <Hint keys={hint.key} label={hint.label} />
    </span>
  ))
}
