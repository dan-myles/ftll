import type { Access } from "@ftll/client"

import { useMutation } from "@tanstack/react-query"

import { Eyebrow } from "#web/components/eyebrow.tsx"
import { plans } from "#web/lib/plans.ts"
import { redirect } from "#web/lib/redirect.ts"
import { api } from "@ftll/client"
import { cn } from "@ftll/ui/lib/utils"

const link = "text-sm font-medium text-brand hover:underline"

/** Updates and support, laid straight on the page under the template cards. */
export function DetailsSection({ access }: { access: Access }) {
  const checkout = useMutation({
    ...api.checkout.sessions.create(),
    ...redirect,
  })
  const plan = plans[access.tier]

  return (
    <section className="grid gap-10 sm:grid-cols-2">
      <div className="flex flex-col gap-3 border-t border-border pt-6">
        <Eyebrow>Updates</Eyebrow>
        <h2 className="font-display text-xl leading-7 font-medium tracking-tight text-foreground">
          Latest code on GitHub
        </h2>
        <p className="text-sm leading-6 text-muted-foreground">
          Lifetime updates land on main. Watch the repository on GitHub to get
          release emails.
        </p>
      </div>

      <div className="flex flex-col gap-3 border-t border-border pt-6">
        <Eyebrow>Support</Eyebrow>
        {plan.support === "none" ? (
          <>
            <h2 className="font-display text-xl leading-7 font-medium tracking-tight text-foreground">
              Not included
            </h2>
            <p className="text-sm leading-6 text-muted-foreground">
              Starter ships with docs and community only. Pro adds lifetime live
              support from us for the same repository.
            </p>
            <button
              type="button"
              className={cn(link, "text-left")}
              disabled={checkout.isPending}
              onClick={() => checkout.mutate({ tier: "pro" })}
            >
              {checkout.isPending ? "Opening checkout…" : "Get Pro support →"}
            </button>
          </>
        ) : (
          <>
            <h2 className="font-display text-xl leading-7 font-medium tracking-tight text-foreground">
              Lifetime, included with {plan.name}
            </h2>
            <p className="text-sm leading-6 text-muted-foreground">
              Email us anything, from setup to architecture questions. Replies
              come from the people who wrote the code.
            </p>
            <a className={link} href="mailto:support@ftll.dev">
              Email support →
            </a>
          </>
        )}
      </div>
    </section>
  )
}
