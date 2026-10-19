import { useSuspenseQuery } from "@tanstack/react-query"
import { createFileRoute } from "@tanstack/react-router"

import { PageHeader } from "#web/components/page-header.tsx"
import { api } from "@ftll/client"

import { Purchases } from "./-components/purchases.tsx"
import { Receipts } from "./-components/receipts.tsx"

export const Route = createFileRoute("/(app)/settings/billing/")({
  loader: ({ context: { queryClient } }) =>
    queryClient.query({ ...api.billing.get(), staleTime: "static" }),
  component: Billing,
})

function Billing() {
  const { data: billing } = useSuspenseQuery(api.billing.get())

  return (
    <main className="mx-auto flex w-full max-w-2xl flex-col gap-12 px-6 pt-16 pb-24">
      <PageHeader
        eyebrow="Account"
        title="Billing."
        description="Your purchases, receipts, and the GitHub account that receives repository access."
      />
      <Purchases purchases={billing.purchases} />
      <Receipts />
    </main>
  )
}
