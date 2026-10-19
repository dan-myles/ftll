import type { Purchase } from "@ftll/client"

import { Link } from "@tanstack/react-router"

import { Eyebrow } from "#web/components/eyebrow.tsx"
import { plans } from "#web/lib/plans.ts"
import { date } from "@ftll/lib/format"

export function Purchases({ purchases }: { purchases: readonly Purchase[] }) {
  return (
    <section className="flex flex-col gap-4">
      <Eyebrow>Purchases</Eyebrow>
      {purchases.length === 0 && (
        <p className="text-base leading-6 text-muted-foreground">
          No purchases yet.{" "}
          <Link
            to="/dashboard"
            className="font-medium text-brand hover:underline"
          >
            Pick a template
          </Link>{" "}
          to get started.
        </p>
      )}
      {purchases.length > 0 && (
        <ul className="flex flex-col border-t border-border">
          {purchases.map((purchase) => {
            const plan = plans[purchase.tier]

            return (
              <li
                key={purchase.tier}
                className="flex flex-col gap-3 border-b border-border py-5 sm:flex-row sm:items-center sm:gap-6"
              >
                <div className="flex flex-1 flex-col gap-0.5">
                  <p className="text-base leading-5 font-medium text-foreground">
                    {plan.name}
                  </p>
                  <p className="text-sm text-muted-foreground">
                    Purchased {date(purchase.purchased_at)} · lifetime updates
                    {plan.support === "lifetime" && " · lifetime support"}
                  </p>
                </div>
              </li>
            )
          })}
        </ul>
      )}
    </section>
  )
}
