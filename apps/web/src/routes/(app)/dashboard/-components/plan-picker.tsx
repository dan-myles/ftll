import { useMutation, useSuspenseQuery } from "@tanstack/react-query"

import { PillButton } from "#web/components/pill-button.tsx"
import { plans } from "#web/lib/plans.ts"
import { redirect } from "#web/lib/redirect.ts"
import { api } from "@ftll/client"
import { money } from "@ftll/lib/format"

export function PlanPicker() {
  const { data: products } = useSuspenseQuery(api.products.list())
  const { data: billing } = useSuspenseQuery(api.billing.get())
  const checkout = useMutation({
    ...api.checkout.sessions.create(),
    ...redirect,
  })

  return (
    <section
      aria-label="Plans"
      className="flex flex-col border-t border-border"
    >
      {products.data.map(({ tier, amount, currency }) => {
        const plan = plans[tier]
        const owned = billing.owned.includes(tier)
        const opening = checkout.isPending && checkout.variables.tier === tier
        const action = opening ? "Opening…" : "Choose plan"

        return (
          <div
            key={tier}
            className="flex flex-col gap-5 border-b border-border py-7 sm:flex-row sm:items-center sm:gap-8"
          >
            <div className="flex flex-1 flex-col gap-1.5">
              <div className="flex flex-wrap items-baseline gap-3">
                <h2 className="font-display text-2xl leading-8 font-medium tracking-tight text-foreground">
                  {plan.name}
                </h2>
                <p className="text-sm leading-4 text-muted-foreground">
                  Built on {plan.base}
                </p>
                {plan.popular && (
                  <p className="rounded-full bg-brand/8 px-2 py-0.5 text-xs leading-4 font-medium tracking-wide text-brand">
                    Most popular
                  </p>
                )}
              </div>
              <p className="text-base leading-6 text-muted-foreground">
                {plan.summary}
              </p>
            </div>
            <p className="font-display text-2xl leading-8 font-light tracking-tight text-foreground sm:w-28 sm:text-right">
              {money(amount, currency)}
            </p>
            <PillButton
              tone={plan.popular ? "brand" : "glass"}
              className="sm:w-32"
              disabled={checkout.isPending || owned}
              onClick={() => checkout.mutate({ tier })}
            >
              {owned ? "Owned" : action}
            </PillButton>
          </div>
        )
      })}
    </section>
  )
}
