import type { Access } from "@ftll/client"

import { plans } from "#web/lib/plans.ts"
import { date } from "@ftll/lib/format"

import { Clone } from "./clone.tsx"
import { Connect } from "./connect.tsx"
import { StatusPill } from "./status-pill.tsx"

/**
 * The purchased template. The body is whatever the customer needs to do next,
 * or the clone command once there is nothing left to do.
 */
export function TemplateCard({ access }: { access: Access }) {
  const plan = plans[access.tier]

  return (
    <section
      aria-label={plan.name}
      className="flex flex-col gap-7 rounded-3xl border border-white/85 bg-white/55 p-6 shadow-[inset_0_1px_0_rgba(255,255,255,0.95),0_18px_44px_-26px_rgba(27,36,34,0.25)] sm:p-8"
    >
      <header className="flex items-start justify-between gap-4">
        <div className="flex flex-col gap-1.5">
          <h2 className="font-display text-2xl leading-8 font-medium tracking-tight text-foreground">
            {plan.name}
          </h2>
          <p className="text-sm leading-5 text-muted-foreground">
            Purchased {date(access.purchased_at)}
            {" · "}built on {plan.base}
          </p>
        </div>
        <StatusPill granted={access.repository !== null} />
      </header>

      {access.repository ? (
        <Clone tier={access.tier} repository={access.repository} />
      ) : (
        <Connect />
      )}
    </section>
  )
}
