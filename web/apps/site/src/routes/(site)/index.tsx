import { createFileRoute } from "@tanstack/react-router"

import { HomeScreen } from "#site/features/site/home-screen/index.tsx"

export const Route = createFileRoute("/(site)/")({
  component: HomeScreen,
})
