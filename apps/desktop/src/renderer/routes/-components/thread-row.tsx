import type { Thread } from "#desktop/shared/ipc.ts"

import { Cell, Fill, Row } from "#desktop/renderer/components/row.tsx"
import { edge, gutter, list } from "#desktop/renderer/lib/columns.ts"
import { cx } from "#desktop/renderer/lib/cx.ts"
import { when } from "#desktop/renderer/lib/when.ts"

/**
 * One thread in the inbox; clicking it opens the thread. The cursor row has
 * the accent bar and a raised background; unread is weight, a mark is `✓`
 * where the unread dot sits, and everything else is dim.
 */
export function ThreadRow({
  thread,
  selected,
  marked,
  onOpen,
}: {
  thread: Thread
  selected: boolean
  marked: boolean
  onOpen: () => void
}) {
  const text = cx(
    thread.unread && "font-medium",
    thread.unread || selected ? "text-bright" : "text-fg",
  )

  return (
    <Row
      aria-current={selected || undefined}
      onClick={onOpen}
      className={cx(selected && "bg-sel")}
      // Keeps the keyboard's row on screen as j and k walk past the edge.
      ref={
        selected
          ? (node) => node?.scrollIntoView({ block: "nearest" })
          : undefined
      }
    >
      <Cell w={gutter.pad} />
      <Cell w={gutter.bar} className="text-accent">
        {selected && "▌"}
      </Cell>
      <Cell w={gutter.gap} />
      <Cell w={gutter.dot} className="text-bright">
        {marked ? "✓" : thread.unread && "●"}
      </Cell>
      <Cell w={1} />
      <Cell w={list.sender} className={text}>
        {thread.from.name}
      </Cell>
      <Cell w={list.count} right className="text-dim">
        {thread.messages > 1 && thread.messages}
      </Cell>
      <Cell w={list.gap} />
      <Fill>
        <span className={text}>{thread.subject}</span>
        <span className="text-dim">{`  ${thread.snippet}`}</span>
      </Fill>
      <Cell w={list.gap} />
      <Cell w={list.label} className="text-dim">
        {thread.label?.toLowerCase()}
      </Cell>
      <Cell w={list.gap} />
      <Cell w={list.time} right className="text-dim">
        {when(thread.at)}
      </Cell>
      <Cell w={1} />
      <Cell w={list.star} className="text-fg">
        {thread.starred && "★"}
      </Cell>
      <Cell w={edge} />
    </Row>
  )
}
