import { Link } from "@tanstack/react-router"

import { PageHeader } from "#web/components/page-header.tsx"
import { PillButton } from "#web/components/pill-button.tsx"

export function NotFound() {
  return (
    <main className="mx-auto flex min-h-svh w-full max-w-2xl flex-col items-start justify-center gap-8 px-6 py-16">
      <PageHeader
        eyebrow="404"
        title="Nothing here."
        description="This page doesn't exist, or it moved. Head home and pick up from there."
      />
      <PillButton asChild>
        <Link to="/">Back home</Link>
      </PillButton>
    </main>
  )
}
