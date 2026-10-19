import { createFileRoute } from "@tanstack/react-router"
import { MotionConfig, motion } from "motion/react"

import { cascade } from "#web/lib/motion.ts"

import { Chips } from "./-components/chips.tsx"
import { Header } from "./-components/header.tsx"
import { Hero } from "./-components/hero/index.tsx"
import { PhaseField } from "./-components/phase-field.tsx"

export const Route = createFileRoute("/(marketing)/")({
  component: Home,
})

function Home() {
  // Public page: a signed-in visitor has already joined, and the flag controls
  // the dashboard links. The authenticated layout decides where sign-ins land.
  const { me } = Route.useRouteContext()
  const dashboard = me?.features.dashboard ?? false

  // The page plays once on arrival: the linework draws, then the header, the
  // hero line by line, and the chips each start a beat after the last.
  return (
    <MotionConfig reducedMotion="user">
      <motion.div
        animate="visible"
        className="relative isolate flex min-h-dvh flex-col antialiased"
        initial="hidden"
        variants={cascade}
      >
        {/* Pinned to the viewport, not the document. On a min-h-dvh element the
          ground stops short of the real scroll height the moment a mobile URL
          bar collapses, which shows the canvas underneath. */}
        <div
          aria-hidden="true"
          className="fixed inset-0 -z-10 overflow-hidden bg-gradient-to-b from-background to-[#E7ECEA]"
        >
          <PhaseField />
        </div>

        <Header joined={me !== null} dashboard={dashboard} />

        {/* pt clears the fixed header so the hero centres in the space that is
          actually visible between the pill and the chips. */}
        <main className="flex flex-1 flex-col items-center justify-center px-6 pt-[72px] pb-8 sm:pt-[90px]">
          <Hero joined={me !== null} dashboard={dashboard} />
        </main>

        <Chips />
      </motion.div>
    </MotionConfig>
  )
}
