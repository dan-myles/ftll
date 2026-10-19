import type { QueryClient } from "@tanstack/react-query"
import type { ReactNode } from "react"

import { TanStackDevtools } from "@tanstack/react-devtools"
import {
  HeadContent,
  Scripts,
  createRootRouteWithContext,
} from "@tanstack/react-router"
import { TanStackRouterDevtoolsPanel } from "@tanstack/react-router-devtools"

import { pageMeta } from "#web/lib/page.ts"
import { api } from "@ftll/client"
import { Toaster } from "@ftll/ui/components/sonner"
import { ThemeProvider } from "@ftll/ui/components/theme-provider"

import appCss from "#web/styles/globals.css?url"

export const Route = createRootRouteWithContext<{
  queryClient: QueryClient
}>()({
  beforeLoad: async ({ context: { queryClient } }) => ({
    me: await queryClient.query(api.account.get()),
  }),
  head: () => ({
    meta: [
      { charSet: "utf-8" },
      { name: "viewport", content: "width=device-width, initial-scale=1" },
      { title: "FTLL | The fastest way to ship with AI." },
      {
        name: "description",
        content:
          "A production SaaS starter for the web. Auth, billing, flags, database, and deploys are already wired. You and your agents start on the product, not the plumbing.",
      },
      ...pageMeta(),
    ],
    links: [
      { rel: "icon", href: "/favicon.svg", type: "image/svg+xml" },
      { rel: "icon", href: "/favicon.ico", sizes: "64x64" },
      { rel: "apple-touch-icon", href: "/logo192.png" },
      { rel: "manifest", href: "/manifest.json" },
      { rel: "stylesheet", href: appCss },
      { rel: "preconnect", href: "https://fonts.googleapis.com" },
      {
        rel: "preconnect",
        href: "https://fonts.gstatic.com",
        crossOrigin: "anonymous",
      },
      {
        rel: "stylesheet",
        href: "https://fonts.googleapis.com/css2?family=Inter:wght@400;500&family=Inter+Tight:wght@300;500&family=JetBrains+Mono:wght@400&display=swap",
      },
    ],
  }),
  // The shell wraps error and not-found screens too, so they keep the document
  // and its stylesheet.
  shellComponent: RootDocument,
})

function RootDocument({ children }: Readonly<{ children: ReactNode }>) {
  return (
    <html lang="en" suppressHydrationWarning>
      <head>
        <HeadContent />
      </head>
      <body className="border-border bg-background font-sans text-foreground">
        <ThemeProvider>
          {children}
          <Toaster />
        </ThemeProvider>
        <TanStackDevtools
          config={{ position: "bottom-right" }}
          plugins={[
            {
              name: "Tanstack Router",
              render: <TanStackRouterDevtoolsPanel />,
            },
          ]}
        />
        <Scripts />
      </body>
    </html>
  )
}
