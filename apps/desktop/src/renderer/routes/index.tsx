import { createFileRoute } from "@tanstack/react-router"

import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@ftll/ui/components/empty"
import { InboxIcon } from "@ftll/ui/components/icons"

export const Route = createFileRoute("/")({
  component: Inbox,
})

/** The inbox. Empty until an account syncs into the local store. */
function Inbox() {
  return (
    <main className="flex flex-1 flex-col">
      <header className="flex h-12 shrink-0 items-center border-b px-6 text-sm font-medium [-webkit-app-region:drag]">
        Inbox
      </header>
      <Empty>
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <InboxIcon />
          </EmptyMedia>
          <EmptyTitle>No accounts yet</EmptyTitle>
          <EmptyDescription>
            Mail you connect syncs to this computer, so it opens instantly and
            works offline.
          </EmptyDescription>
        </EmptyHeader>
      </Empty>
    </main>
  )
}
