import { useSuspenseQuery } from "@tanstack/react-query"
import { Link, Navigate, createFileRoute } from "@tanstack/react-router"
import { z } from "zod"

import { PageHeader } from "#web/components/page-header.tsx"
import { PillButton } from "#web/components/pill-button.tsx"
import { api, Tier } from "@ftll/client"
import { Spinner } from "@ftll/ui/components/spinner"

/**
 * Where hosted checkout returns the browser after payment.
 *
 * The redirect carries no proof of payment; Polar's order does. This page
 * polls billing until the order shows, then moves on. Repository access is
 * the dashboard's job: Polar delivers it once GitHub is connected.
 */
export const Route = createFileRoute("/(app)/checkout/")({
  validateSearch: z.object({ tier: z.enum(Tier) }),
  loader: ({ context: { queryClient } }) =>
    queryClient.query({ ...api.billing.get(), staleTime: "static" }),
  component: Checkout,
})

function Checkout() {
  const { tier } = Route.useSearch()
  // Polls until billing owns the tier, then stops. Owning Pro covers a Starter checkout.
  const { data: billing } = useSuspenseQuery({
    ...api.billing.get(),
    refetchInterval: (query) =>
      query.state.data?.owned.includes(tier) ? false : 3000,
  })

  if (billing.owned.includes(tier)) {
    return <Navigate to="/dashboard" replace />
  }

  return (
    <main className="mx-auto flex w-full max-w-2xl flex-col items-start gap-6 px-6 pt-16 pb-24">
      <PageHeader
        eyebrow="Checkout"
        title="Confirming your purchase."
        description="We’re waiting for payment confirmation. Your template will appear as soon as access is ready."
      />
      <Spinner className="size-5 text-muted-foreground" />
      <PillButton asChild>
        <Link to="/dashboard">Back to templates</Link>
      </PillButton>
    </main>
  )
}
