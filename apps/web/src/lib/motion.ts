/*
 * The landing page's motion language. Every animated element names one of
 * these variants and inherits `hidden` or `visible` from the nearest ancestor
 * that sets `initial`, so a parent decides when its subtree plays and the
 * variants decide how. Outside such an ancestor the variants never apply.
 */
import type { Variants } from "motion/react"

import { stagger } from "motion/react"

const ease = [0.22, 1, 0.36, 1] as const

/** Plays its children one after another without moving itself. */
export const cascade: Variants = {
  visible: { transition: { delayChildren: stagger(0.12) } },
}

/** Rises into place out of a soft blur. For text and small blocks. */
export const rise: Variants = {
  hidden: { opacity: 0, y: 24, filter: "blur(8px)" },
  visible: {
    opacity: 1,
    y: 0,
    filter: "blur(0px)",
    transition: { duration: 0.8, ease },
  },
}

/** Drops in from above. For the floating header. */
export const drop: Variants = {
  hidden: { opacity: 0, y: -16 },
  visible: { opacity: 1, y: 0, transition: { duration: 0.8, ease } },
}

/** Draws a path from its start. For the background linework. */
export const draw: Variants = {
  hidden: { pathLength: 0, opacity: 0 },
  visible: {
    pathLength: 1,
    opacity: 1,
    transition: { duration: 2.4, ease },
  },
}
