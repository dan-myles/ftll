import type { Mode } from "#desktop/renderer/lib/mode.ts"
import type { KeyboardEvent, Ref } from "react"

import { useState } from "react"

import { cx } from "#desktop/renderer/lib/cx.ts"

/** The element a field renders, so a parent can focus it. */
export type Input = HTMLInputElement | HTMLTextAreaElement

/**
 * A text field drawn on the grid, with the caret as a full accent cell.
 *
 * @remarks
 * The browser's own field is laid over a mirror of its text and made
 * transparent: it keeps the typing, selection and clipboard, while the mirror
 * draws the text and a block caret at the selection, which the browser
 * cannot draw. Both use the same face and wrapping, so they line up cell for
 * cell. A field that is `current` but not focused shows a hollow caret, the
 * way a text editor does in normal mode; Escape leaves it that way.
 */
export function Field({
  value,
  onChange,
  onKeyDown,
  ref,
  current,
  multiline,
  secret,
  mode = "insert",
  autoFocus,
  placeholder,
  label,
  className,
}: {
  value: string
  onChange: (value: string) => void
  onKeyDown?: (event: KeyboardEvent<Input>) => void
  ref?: Ref<Input>
  /** The field the cursor is on, which keeps a caret while unfocused. */
  current?: boolean
  multiline?: boolean
  secret?: boolean
  /** The mode focusing the field puts the app in: insert, unless it is the `:` line or the palette. */
  mode?: Mode
  autoFocus?: boolean
  /** What an empty field shows while unfocused, in faint. */
  placeholder?: string
  label: string
  className?: string
}) {
  const [at, setAt] = useState(value.length)

  const shown = secret ? "•".repeat(value.length) : value
  const index = Math.min(at, shown.length)
  const under = shown[index]
  const before = shown.slice(0, index)
  const after = shown.slice(
    under === "\n" || under === undefined ? index : index + 1,
  )

  function keys(event: KeyboardEvent<Input>) {
    onKeyDown?.(event)
    if (event.key === "Escape") {
      event.preventDefault()
      event.currentTarget.blur()
    }
  }

  const shared = {
    ref: ref as Ref<HTMLInputElement> & Ref<HTMLTextAreaElement>,
    value,
    autoFocus,
    "aria-label": label,
    "data-mode": mode,
    spellCheck: false,
    autoComplete: "off",
    onChange: (event: { currentTarget: Input }) => {
      onChange(event.currentTarget.value)
      setAt(
        event.currentTarget.selectionStart ?? event.currentTarget.value.length,
      )
    },
    onSelect: (event: { currentTarget: Input }) => {
      setAt(
        event.currentTarget.selectionStart ?? event.currentTarget.value.length,
      )
    },
    onKeyDown: keys,
    className: cx(
      "absolute inset-0 m-0 size-full resize-none overflow-hidden border-0 bg-transparent p-0 font-mono text-base leading-row text-transparent caret-transparent outline-none select-text",
      multiline ? "break-words whitespace-pre-wrap" : "whitespace-pre",
    ),
  }

  return (
    <span
      className={cx(
        "group relative min-h-row",
        multiline ? "block" : "inline-block align-top",
        className,
      )}
    >
      <span
        aria-hidden
        className={cx(
          "block min-h-row text-bright",
          multiline ? "break-words whitespace-pre-wrap" : "whitespace-pre",
        )}
      >
        {before}
        {placeholder && !value && (
          <span className="text-faint group-focus-within:hidden">
            {placeholder}
          </span>
        )}
        <span
          className={cx(
            "inline-block h-row w-[1ch] align-top",
            "group-focus-within:bg-accent group-focus-within:text-on-accent group-focus-within:ring-0",
            current && "ring-1 ring-accent ring-inset",
            placeholder && !value && "hidden group-focus-within:inline-block",
          )}
        >
          {under === "\n" || under === undefined ? " " : under}
        </span>
        {after}
        {after.endsWith("\n") && " "}
      </span>
      {multiline ? (
        <textarea {...shared} rows={1} />
      ) : (
        <input {...shared} type={secret ? "password" : "text"} />
      )}
    </span>
  )
}
