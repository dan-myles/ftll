import type { Access } from "@ftll/client"

import { PageHeader } from "#web/components/page-header.tsx"

const copy: Record<
  "pending" | "granted",
  { title: string; description: string }
> = {
  pending: {
    title: "Where should the code go?",
    description:
      "Connect the GitHub account that should have access in your billing portal. Polar invites it as a read-only collaborator, and this page updates on its own.",
  },
  granted: {
    title: "Ready to clone.",
    description:
      "Your GitHub account has access. Pull the repository, follow the setup guide, and you are shipping in an afternoon.",
  },
}

export function Headline({ access }: { access: Access }) {
  return (
    <PageHeader
      eyebrow="Your templates"
      {...(access.repository ? copy.granted : copy.pending)}
    />
  )
}
