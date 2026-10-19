import type { Tier } from "@ftll/client"

interface Plan {
  readonly name: string
  readonly summary: string
  /** One line of expectation setting shown next to the clone command. */
  readonly setup: string
  readonly popular: boolean
  readonly base: "Convex"
  readonly support: "none" | "lifetime"
}

/**
 * What the app shows for each tier: its name, copy, and support level. Prices
 * come from Polar through `api.products.list()`.
 */
export const plans: Readonly<Record<Tier, Plan>> = {
  starter: {
    name: "Starter",
    summary: "Full source and lifetime updates. Docs and community only.",
    setup: "About 30 minutes with Bun and an AWS account.",
    popular: false,
    base: "Convex",
    support: "none",
  },
  pro: {
    name: "Pro",
    summary: "Everything in Starter, plus lifetime live support from us.",
    setup: "About 30 minutes with Bun and an AWS account.",
    popular: true,
    base: "Convex",
    support: "lifetime",
  },
}
