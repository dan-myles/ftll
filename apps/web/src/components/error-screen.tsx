import type { ErrorComponentProps } from "@tanstack/react-router"

import { useQueryErrorResetBoundary } from "@tanstack/react-query"
import { Link, useRouter } from "@tanstack/react-router"

import { PageHeader } from "#web/components/page-header.tsx"
import { PillButton } from "#web/components/pill-button.tsx"
import { messageOf } from "@ftll/client"

/**
 * The router's default error component. A plain page block, so it fits inside
 * whichever layout the failing route belongs to.
 */
export function ErrorScreen({ error }: ErrorComponentProps) {
  const router = useRouter()
  const { reset } = useQueryErrorResetBoundary()

  return (
    <main
      role="alert"
      className="mx-auto flex w-full max-w-2xl flex-col items-start gap-8 px-6 pt-16 pb-24"
    >
      <PageHeader
        eyebrow="Something went wrong"
        title="This page hit a snag."
        description={messageOf(error)}
      />
      <div className="flex flex-wrap gap-3">
        <PillButton
          onClick={() => {
            // A failed suspense query rethrows its cached error until the boundary resets.
            reset()
            void router.invalidate()
          }}
        >
          Try again
        </PillButton>
        <PillButton tone="glass" asChild>
          <Link to="/">Back home</Link>
        </PillButton>
      </div>
    </main>
  )
}
