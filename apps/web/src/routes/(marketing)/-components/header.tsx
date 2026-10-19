import { Link } from "@tanstack/react-router"
import { motion } from "motion/react"

import { Logo } from "#web/components/logo.tsx"
import { PillButton } from "#web/components/pill-button.tsx"
import { drop } from "#web/lib/motion.ts"

/**
 * Floating pill. Its 342/560 widths are the same column the subhead and the
 * waitlist pill sit in, so all three share one pair of vertical edges.
 */
export function Header({
  joined,
  dashboard,
}: {
  joined: boolean
  dashboard: boolean
}) {
  return (
    <motion.header
      className="fixed inset-x-0 top-4 z-50 flex justify-center px-6 sm:top-7 sm:px-0"
      variants={drop}
    >
      <div className="flex h-14 w-full max-w-[342px] items-center justify-between rounded-full border border-white/75 bg-white/42 pr-2 pl-5 shadow-[inset_0_1px_0_rgba(255,255,255,0.9),0_12px_32px_-18px_rgba(27,36,34,0.30)] backdrop-blur-2xl backdrop-saturate-150 sm:h-[62px] sm:max-w-[560px] sm:pr-2.5 sm:pl-6">
        <Logo />
        <PillButton tone="glass" size="sm" asChild>
          {joined && dashboard ? (
            <Link to="/dashboard">Dashboard</Link>
          ) : (
            <a href={joined ? "/api/v1/auth/sign_out" : "#waitlist"}>
              {joined ? "Sign out" : "Join the waitlist"}
            </a>
          )}
        </PillButton>
      </div>
    </motion.header>
  )
}
