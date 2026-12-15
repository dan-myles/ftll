import type { ReactNode } from "react"

import { HeadContent, Scripts, createRootRoute } from "@tanstack/react-router"

import { TITLE, pageMeta } from "#site/lib/page.ts"

import appCss from "#site/styles/globals.css?url"

export const Route = createRootRoute({
  head: () => ({
    meta: [
      { charSet: "utf-8" },
      { content: "width=device-width, initial-scale=1", name: "viewport" },
      { title: TITLE },
      ...pageMeta(),
      {
        content: "#f7f6f1",
        media: "(prefers-color-scheme: light)",
        name: "theme-color",
      },
      {
        content: "#171816",
        media: "(prefers-color-scheme: dark)",
        name: "theme-color",
      },
      { content: "light dark", name: "color-scheme" },
    ],
    links: [
      {
        as: "font",
        crossOrigin: "anonymous",
        href: "/fonts/space-grotesk.woff2",
        rel: "preload",
        type: "font/woff2",
      },
      { href: appCss, rel: "stylesheet" },
      { href: "/favicon.svg", rel: "icon", type: "image/svg+xml" },
      { href: "/favicon.ico", rel: "icon", sizes: "32x32" },
      { href: "/apple-touch-icon.png", rel: "apple-touch-icon" },
      { href: "/manifest.webmanifest", rel: "manifest" },
    ],
  }),
  shellComponent: RootDocument,
})

function RootDocument({ children }: Readonly<{ children: ReactNode }>) {
  return (
    <html lang="en">
      <head>
        <HeadContent />
      </head>
      <body>
        {children}
        <Scripts />
      </body>
    </html>
  )
}
