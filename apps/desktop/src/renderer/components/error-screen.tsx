import type { ErrorComponentProps } from "@tanstack/react-router"

import { useQueryErrorResetBoundary } from "@tanstack/react-query"
import { useRouter } from "@tanstack/react-router"

import {
  Blank,
  Cell,
  Fill,
  Hint,
  Row,
} from "#desktop/renderer/components/row.tsx"
import { useKeys } from "#desktop/renderer/hooks/use-keys.ts"
import { margin } from "#desktop/renderer/lib/columns.ts"

/** The router's default error component: the error tag, the message, and `r` to try again. */
export function ErrorScreen({ error }: ErrorComponentProps) {
  const router = useRouter()
  const { reset } = useQueryErrorResetBoundary()

  function retry() {
    // A failed suspense query rethrows its cached error until the boundary resets.
    reset()
    void router.invalidate()
  }

  const keys = useKeys({ r: retry })

  return (
    <main ref={keys} role="alert" className="flex min-h-0 flex-1 flex-col">
      <Blank n={2} />
      <Row>
        <Cell w={margin} />
        <Fill>
          <span className="bg-bright text-bg"> error </span>
          <span className="text-dim select-text">
            {" "}
            {error instanceof Error ? error.message : String(error)}
          </span>
        </Fill>
      </Row>
      <Row>
        <Cell w={margin} />
        <Fill>
          <Hint keys="r" label="try again" />
        </Fill>
      </Row>
    </main>
  )
}
