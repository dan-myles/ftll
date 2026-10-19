import { useSuspenseQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import { query } from "#desktop/renderer/lib/bridge.ts"
import { InboxIcon } from "@ftll/ui/components/icons"

/** The mailbox list, with the running version at its foot. */
export function Sidebar() {
  const { data: info } = useSuspenseQuery(query("app.info"))

  return (
    <nav className="flex w-56 shrink-0 flex-col border-r bg-sidebar text-sidebar-foreground">
      {/* Clears macOS's inset traffic lights and lets the window be dragged. */}
      <div className="h-12 shrink-0 [-webkit-app-region:drag]" />
      <ul className="flex flex-1 flex-col gap-0.5 px-2">
        <li>
          <Link
            to="/"
            className="flex h-8 items-center gap-2 rounded-md px-2 text-sm hover:bg-sidebar-accent data-[status=active]:bg-sidebar-accent data-[status=active]:text-sidebar-accent-foreground"
          >
            <InboxIcon className="size-4" />
            Inbox
          </Link>
        </li>
      </ul>
      <p className="px-4 py-3 font-mono text-xs text-muted-foreground">
        {info.name} {info.version}
      </p>
    </nav>
  )
}
