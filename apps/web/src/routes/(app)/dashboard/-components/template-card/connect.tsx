import { useMutation } from "@tanstack/react-query"

import { PillButton } from "#web/components/pill-button.tsx"
import { redirect } from "#web/lib/redirect.ts"
import { api } from "@ftll/client"

/** Polar's portal owns the GitHub connection; this opens it signed in. */
export function Connect() {
  const portal = useMutation({
    ...api.billingPortal.sessions.create(),
    ...redirect,
  })

  return (
    <div className="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
      <PillButton disabled={portal.isPending} onClick={() => portal.mutate()}>
        {portal.isPending ? "Opening…" : "Connect GitHub"}
      </PillButton>
      <p className="max-w-xs text-sm text-muted-foreground sm:text-right">
        Choose the GitHub account that should receive the invitation. You can
        change it later from the same portal.
      </p>
    </div>
  )
}
