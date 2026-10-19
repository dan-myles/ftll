import type { ErrorComponentProps } from "@tanstack/react-router"

import { useQueryErrorResetBoundary } from "@tanstack/react-query"
import { useRouter } from "@tanstack/react-router"

import { Button } from "@ftll/ui/components/button"

/** The router's default error component, shown in the content pane. */
export function ErrorScreen({ error }: ErrorComponentProps) {
  const router = useRouter()
  const { reset } = useQueryErrorResetBoundary()

  return (
    <main
      role="alert"
      className="flex flex-1 flex-col items-start justify-center gap-4 px-10"
    >
      <h1 className="text-lg font-medium">Something went wrong.</h1>
      <p className="max-w-prose text-sm text-muted-foreground select-text">
        {error instanceof Error ? error.message : String(error)}
      </p>
      <Button
        variant="outline"
        onClick={() => {
          // A failed suspense query rethrows its cached error until the boundary resets.
          reset()
          void router.invalidate()
        }}
      >
        Try again
      </Button>
    </main>
  )
}
