import { useSuspenseQuery } from "@tanstack/react-query"
import { createFileRoute } from "@tanstack/react-router"

import { PageHeader } from "#web/components/page-header.tsx"
import { api } from "@ftll/client"

import { DetailsSection } from "./-components/details-section.tsx"
import { Headline } from "./-components/headline.tsx"
import { PlanPicker } from "./-components/plan-picker.tsx"
import { TemplateCard } from "./-components/template-card/index.tsx"

export const Route = createFileRoute("/(app)/dashboard/")({
  loader: ({ context: { queryClient } }) =>
    Promise.all([
      queryClient.query({ ...api.billing.get(), staleTime: "static" }),
      queryClient.query({ ...api.products.list(), staleTime: "static" }),
    ]),
  component: Dashboard,
})

function Dashboard() {
  const { data: billing } = useSuspenseQuery(api.billing.get())
  const { access } = billing

  return (
    <main className="mx-auto flex w-full max-w-2xl flex-col gap-12 px-6 pt-16 pb-24">
      {access ? (
        <>
          <Headline access={access} />
          <TemplateCard access={access} />
          <DetailsSection access={access} />
        </>
      ) : (
        <PageHeader
          eyebrow="Your templates"
          title="Pick a template."
          description="Pay once and own the source. Every plan includes lifetime updates, and refunds are easy within 14 days."
        />
      )}
      <PlanPicker />
    </main>
  )
}
