import { Outlet, createFileRoute, redirect } from "@tanstack/react-router"

import { AppNav } from "#web/components/app-nav/index.tsx"

export const Route = createFileRoute("/(app)")({
  beforeLoad: ({ context: { me } }) => {
    if (!me) {
      throw redirect({ href: "/api/v1/auth/sign_in" })
    }

    if (!me.features.dashboard) {
      throw redirect({ to: "/" })
    }

    return { me }
  },
  head: ({ match }) => {
    const href = match.context.me.avatar_url
    if (!href) {
      return {}
    }
    return {
      links: [{ rel: "preload", as: "image", href, fetchPriority: "high" }],
    }
  },
  component: App,
})

function App() {
  return (
    <div className="relative isolate flex min-h-dvh flex-col antialiased">
      <div
        aria-hidden="true"
        className="fixed inset-0 -z-10 bg-gradient-to-b from-background to-[#E7ECEA]"
      />
      <AppNav />
      <Outlet />
    </div>
  )
}
