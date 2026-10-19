import { motion } from "motion/react"

import { cascade, rise } from "#web/lib/motion.ts"

import { WaitlistCta } from "./waitlist-cta.tsx"

export function Hero({
  joined,
  dashboard,
}: {
  joined: boolean
  dashboard: boolean
}) {
  return (
    <motion.section
      className="relative flex w-full max-w-[820px] flex-col items-center"
      id="waitlist"
      variants={cascade}
    >
      <h1 className="text-center font-display text-[44px] leading-[46px] font-light tracking-[-0.03em] text-foreground sm:text-[56px] sm:leading-[58px] lg:text-[68px] lg:leading-[70px] xl:text-[80px] xl:leading-[82px] 2xl:text-[92px] 2xl:leading-[92px]">
        <motion.span className="block" variants={rise}>
          The fastest way
        </motion.span>
        <motion.span className="block" variants={rise}>
          to ship with AI.
        </motion.span>
      </h1>

      <motion.p
        className="mt-5 max-w-[330px] text-center text-[16px] leading-[27px] tracking-[-0.006em] text-muted-foreground sm:mt-[26px] sm:max-w-[560px] sm:text-[18px] sm:leading-[30px]"
        variants={rise}
      >
        A production SaaS starter for the web. Auth, billing, flags, database,
        and deploys are already wired. You and your agents start on the product,
        not the plumbing.
      </motion.p>

      <motion.div
        className="mt-[34px] flex w-full justify-center sm:mt-10"
        variants={rise}
      >
        <WaitlistCta joined={joined} dashboard={dashboard} />
      </motion.div>
    </motion.section>
  )
}
