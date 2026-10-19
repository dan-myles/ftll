import { useSuspenseQuery } from "@tanstack/react-query"
import { Navigate, createFileRoute, redirect } from "@tanstack/react-router"
import { z } from "zod"

import { query } from "#desktop/renderer/lib/bridge.ts"
import { splits } from "#desktop/shared/ipc.ts"

import { Conversation } from "./-components/conversation/index.tsx"

export const Route = createFileRoute("/thread/$id/")({
  validateSearch: z.object({
    split: z.enum(splits).optional(),
    /** Opens with a reply already started, for `r` from the inbox. */
    reply: z.boolean().optional(),
  }),
  loader: async ({ context: { queryClient }, params: { id } }) => {
    const [conversation] = await Promise.all([
      queryClient.query({
        ...query("threads.get", { id }),
        staleTime: "static",
      }),
      queryClient.query({ ...query("threads.list"), staleTime: "static" }),
    ])
    if (!conversation) {
      throw redirect({ to: "/" })
    }
  },
  component: Reading,
})

/** A thread opened for reading, among the threads of its split. */
function Reading() {
  const { id } = Route.useParams()
  const { split = "important", reply = false } = Route.useSearch()
  const { data: account } = useSuspenseQuery(query("account.get"))
  const { data: conversation } = useSuspenseQuery(query("threads.get", { id }))
  const { data: threads } = useSuspenseQuery(query("threads.list"))

  if (!conversation) {
    return <Navigate to="/" search={{ split }} />
  }

  return (
    <Conversation
      key={id}
      thread={conversation.thread}
      messages={conversation.messages}
      threads={threads.filter((thread) => thread.split === split)}
      split={split}
      me={account?.email ?? ""}
      replying={reply}
    />
  )
}
