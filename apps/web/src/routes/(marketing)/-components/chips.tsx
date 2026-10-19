import { motion } from "motion/react"

import { cascade, rise } from "#web/lib/motion.ts"
import { cn } from "@ftll/ui/lib/utils"

const chips = [
  "Full-stack web",
  "Auth wired",
  "Billing as code",
  "Typed end to end",
  "Infra and CI",
]

export function Chips() {
  return (
    <motion.div
      className="flex flex-wrap items-center justify-center gap-2 px-6 pt-4 pb-12 sm:gap-2.5 sm:pb-[72px]"
      variants={cascade}
    >
      {chips.map((chip, index) => (
        <motion.span
          className={cn(
            "flex h-[38px] shrink-0 items-center justify-center rounded-full border border-white/70 bg-white/40 px-4 text-[13px] tracking-[-0.006em] whitespace-nowrap text-[#3E4B48] backdrop-blur-xl backdrop-saturate-150 sm:h-10 sm:px-5 sm:text-[14px]",
            index === chips.length - 1 && "hidden sm:flex",
          )}
          key={chip}
          variants={rise}
        >
          {chip}
        </motion.span>
      ))}
    </motion.div>
  )
}
