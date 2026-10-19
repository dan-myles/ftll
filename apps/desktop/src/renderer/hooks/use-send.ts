import type { Draft } from "#desktop/shared/ipc.ts"

import { useMutation, useQueryClient } from "@tanstack/react-query"

import { bridge, query } from "#desktop/renderer/lib/bridge.ts"
import { act, say } from "#desktop/renderer/lib/undo.ts"

/** How long a sent message waits before it leaves, so it can be taken back. */
const grace = 5000

/**
 * Sends drafts with undo: a draft waits five seconds behind a countdown in
 * the command line, and `z` hands it back to `restore` to reopen where it
 * was written.
 *
 * @remarks
 * A send that fails also hands the draft back, so nothing a person wrote is
 * lost. After a reply lands, its thread and the inbox refetch.
 */
export function useSend(restore: (draft: Draft) => void) {
  const client = useQueryClient()
  const send = useMutation({
    mutationFn: (draft: Draft) => bridge.invoke("messages.send", draft),
    onSuccess: async (_result, draft) => {
      await client.invalidateQueries({
        queryKey: query("threads.list").queryKey,
      })
      if (draft.thread) {
        await client.invalidateQueries({
          queryKey: query("threads.get", { id: draft.thread }).queryKey,
        })
      }
    },
    onError: (error, draft) => {
      say({ verb: `could not send · ${error.message}`, error: true })
      restore(draft)
    },
  })

  /** Sends a draft after the grace period; `to` is who the line says it went to. */
  return (draft: Draft, to: string) => {
    const timer = setTimeout(() => send.mutate(draft), grace)
    act({
      toast: {
        verb: "sent",
        object: draft.subject,
        context: `→ ${to}`,
        until: Date.now() + grace,
      },
      undo: () => {
        clearTimeout(timer)
        restore(draft)
      },
    })
  }
}
