import { Link } from "@tanstack/react-router"

import { PillButton } from "#web/components/pill-button.tsx"

/**
 * Signing in is the waitlist. WorkOS records the account, `provision` gives it
 * an application user, and the `(app)` layout decides between the waitlist and dashboard.
 */
export function WaitlistCta({
  joined,
  dashboard,
}: {
  joined: boolean
  dashboard: boolean
}) {
  if (joined && dashboard) {
    return (
      <PillButton size="lg" className="w-full max-w-85.5 sm:w-auto" asChild>
        <Link to="/dashboard">Open your dashboard</Link>
      </PillButton>
    )
  }

  if (joined) {
    return (
      <p className="max-w-[560px] text-center text-[17px] leading-[28px] text-foreground">
        You&rsquo;re on the list. We&rsquo;ll email you when it opens up.
      </p>
    )
  }

  return (
    <PillButton size="lg" className="w-full max-w-85.5 sm:w-auto" asChild>
      <a href="/api/v1/auth/sign_in">Join the waitlist</a>
    </PillButton>
  )
}
