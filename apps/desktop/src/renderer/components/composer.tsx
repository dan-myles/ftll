import type { Input } from "#desktop/renderer/components/field.tsx"
import type { Composer, Name } from "#desktop/renderer/hooks/use-composer.ts"
import type { KeyboardEvent } from "react"

import { Field } from "#desktop/renderer/components/field.tsx"
import { Blank, Cell, Fill, Row } from "#desktop/renderer/components/row.tsx"
import { margin, wrap } from "#desktop/renderer/lib/columns.ts"

/** The columns a composer's field labels take. */
const label = 10

/** One field's text, wired to the composer's cursor and Tab order. */
function Typed({
  composer,
  name,
  multiline,
  placeholder,
}: {
  composer: Composer
  name: Name
  multiline?: boolean
  placeholder?: string
}) {
  function keys(event: KeyboardEvent<Input>) {
    if (event.key === "Tab") {
      event.preventDefault()
      composer.step(event.shiftKey ? -1 : 1)
      return
    }
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault()
      composer.submit()
    }
  }

  return (
    <Field
      label={name}
      value={composer.text[name]}
      onChange={(value) =>
        composer.setText({ ...composer.text, [name]: value })
      }
      onKeyDown={keys}
      ref={(node) => composer.register(name, node)}
      current={composer.field === name}
      autoFocus={composer.field === name}
      multiline={multiline}
      placeholder={placeholder}
    />
  )
}

/** A draft's body, wrapped at 72 columns, with the accent caret. */
export function Body({ composer, at }: { composer: Composer; at: number }) {
  return (
    <div className="flex shrink-0">
      <Cell w={at} />
      <div style={{ width: `${wrap}ch` }}>
        <Typed composer={composer} name="body" multiline />
      </div>
    </div>
  )
}

/**
 * A new message, filling the screen: plain rows for `to`, `cc` and
 * `subject`, then the body. There are no boxes; the focused field is the
 * one holding the caret.
 */
export function Compose({
  composer,
  back,
  onBack,
}: {
  composer: Composer
  back: string
  onBack: () => void
}) {
  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
      <Blank n={2} />
      <Row>
        <Cell w={margin} />
        <Fill className="text-dim">
          <button type="button" onClick={onBack}>
            ‹ {back}
          </button>
        </Fill>
      </Row>
      <Blank />
      <Row>
        <Cell w={margin} />
        <Fill className="font-semibold text-bright">New message</Fill>
      </Row>
      <Blank />
      {(["to", "cc", "subject"] as const).map((name) => (
        <Row key={name}>
          <Cell w={margin} />
          <Cell w={label} className="text-dim">
            {name}
          </Cell>
          <Fill className="flex">
            <div className="flex-1">
              <Typed
                composer={composer}
                name={name}
                placeholder={name === "cc" ? "—" : undefined}
              />
            </div>
          </Fill>
          <Cell w={margin} />
        </Row>
      ))}
      <Blank />
      <Body composer={composer} at={margin} />
      <Blank n={2} />
    </div>
  )
}
