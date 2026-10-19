import {
  Blank,
  Cell,
  Fill,
  Hints,
  Row,
} from "#desktop/renderer/components/row.tsx"
import { margin } from "#desktop/renderer/lib/columns.ts"

/** What an emptied split says, on row 17, and the keys that lead somewhere else. */
export function InboxZero({ name, next }: { name: string; next: string }) {
  return (
    <>
      <Blank n={13} />
      <Row>
        <Cell w={margin} />
        <Fill className="text-bright">Nothing in {name}.</Fill>
      </Row>
      <Row>
        <Cell w={margin} />
        <Fill>
          <Hints
            hints={[
              { key: "Tab", label: next },
              { key: "c", label: "compose" },
              { key: "?", label: "keys" },
            ]}
          />
        </Fill>
      </Row>
    </>
  )
}
