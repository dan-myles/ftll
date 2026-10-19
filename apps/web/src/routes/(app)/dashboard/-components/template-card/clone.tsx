import type { Access, Tier } from "@ftll/client"

import { useState } from "react"

import { PillButton } from "#web/components/pill-button.tsx"
import { plans } from "#web/lib/plans.ts"

export function Clone({
  tier,
  repository,
}: {
  tier: Tier
  repository: NonNullable<Access["repository"]>
}) {
  const plan = plans[tier]
  const { owner, name } = repository
  const page = `https://github.com/${owner}/${name}`
  const command = `git clone git@github.com:${owner}/${name}.git`
  const [copied, setCopied] = useState(false)

  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center justify-between gap-3 rounded-2xl bg-foreground py-2 pr-2 pl-5">
        <code className="overflow-x-auto font-mono text-sm leading-5 whitespace-nowrap text-background/90">
          {command}
        </code>
        <PillButton
          tone="dark"
          size="sm"
          onClick={async () => {
            await navigator.clipboard.writeText(command)
            setCopied(true)
            setTimeout(() => setCopied(false), 1500)
          }}
        >
          {copied ? "Copied" : "Copy"}
        </PillButton>
      </div>
      <div className="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
        <div className="flex flex-wrap gap-2">
          <PillButton asChild>
            <a href={page} rel="noreferrer" target="_blank">
              Open on GitHub
            </a>
          </PillButton>
          <PillButton tone="glass" asChild>
            <a
              href={`${page}/blob/main/docs/SETUP.md`}
              rel="noreferrer"
              target="_blank"
            >
              Setup guide
            </a>
          </PillButton>
        </div>
        <p className="max-w-xs text-sm text-muted-foreground sm:text-right">
          {plan.setup}
        </p>
      </div>
    </div>
  )
}
