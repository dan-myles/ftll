import { useMutation, useSuspenseQuery } from "@tanstack/react-query"

import { Eyebrow } from "#web/components/eyebrow.tsx"
import { PillButton } from "#web/components/pill-button.tsx"
import { redirect } from "#web/lib/redirect.ts"
import { api } from "@ftll/client"

export function Receipts() {
  const { data: billing } = useSuspenseQuery(api.billing.get())
  const portal = useMutation({
    ...api.billingPortal.sessions.create(),
    ...redirect,
  })
  const bought = billing.purchases.length > 0

  return (
    <section className="flex flex-col items-start gap-4">
      <Eyebrow>Receipts and invoices</Eyebrow>
      <p className="text-base leading-6 text-muted-foreground">
        {bought
          ? "View receipts, download invoices, manage payment details, and change the GitHub account that has repository access."
          : "Your receipts will appear here after your first purchase."}
      </p>
      {bought && (
        <PillButton disabled={portal.isPending} onClick={() => portal.mutate()}>
          {portal.isPending ? "Opening…" : "Open billing portal →"}
        </PillButton>
      )}
    </section>
  )
}
