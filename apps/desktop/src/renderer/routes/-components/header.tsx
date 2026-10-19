import type { splits } from "#desktop/shared/ipc.ts"

import { Blank, Cell, Fill, Row } from "#desktop/renderer/components/row.tsx"
import { margin } from "#desktop/renderer/lib/columns.ts"
import { cx } from "#desktop/renderer/lib/cx.ts"

type Split = (typeof splits)[number]

const names: Record<Split, string> = { important: "Important", other: "Other" }

/**
 * Rows 0 to 3 of the inbox: two empty rows, then the splits with their
 * unread counts and the account on the right. The active split is bright
 * and bold; the other is entirely dim.
 */
export function Header({
  split,
  counts,
  account,
  onSplit,
}: {
  split: Split
  counts: Record<Split, number>
  account: string
  onSplit: (split: Split) => void
}) {
  return (
    <>
      <Blank n={2} />
      <Row>
        <Cell w={margin} />
        {(Object.keys(names) as Split[]).map((each, index) => (
          <Cell key={each} w={index === 0 ? 20 : 16}>
            <button
              type="button"
              onClick={() => onSplit(each)}
              className={cx(
                each === split ? "font-semibold text-bright" : "text-dim",
              )}
            >
              {names[each]}
            </button>
            <span className="text-dim">{`  ${counts[each]}`}</span>
          </Cell>
        ))}
        <Fill />
        <Cell w={30} right className="text-dim">
          {account}
        </Cell>
        <Cell w={margin} />
      </Row>
      <Blank />
    </>
  )
}
