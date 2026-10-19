import type { Input, Thread } from "#desktop/shared/ipc.ts"

import { useMutation, useQueryClient } from "@tanstack/react-query"

import { bridge, query } from "#desktop/renderer/lib/bridge.ts"

/**
 * Changes one thread, updating the inbox and the open thread before main
 * answers so every key press lands at once.
 *
 * @remarks
 * Done, starred and unread apply to the cached list and thread immediately.
 * Bringing a thread back from done waits for main, which still has it;
 * either way both refetch afterwards, and a failure restores the list.
 */
export function useChange() {
  const client = useQueryClient()
  const list = query("threads.list").queryKey

  return useMutation({
    mutationFn: (change: Input<"threads.update">) =>
      bridge.invoke("threads.update", change),
    onMutate: async (change) => {
      const one = query("threads.get", { id: change.id }).queryKey
      await client.cancelQueries({ queryKey: list })
      const before = client.getQueryData(list)

      const apply = (thread: Thread): Thread => ({
        ...thread,
        starred: change.starred ?? thread.starred,
        unread: change.unread ?? thread.unread,
      })
      client.setQueryData(list, (threads) =>
        threads?.flatMap((thread) => {
          if (thread.id !== change.id) {
            return [thread]
          }
          return change.done ? [] : [apply(thread)]
        }),
      )
      client.setQueryData(
        one,
        (conversation) =>
          conversation && {
            ...conversation,
            thread: apply(conversation.thread),
          },
      )

      return { before }
    },
    onError: (_error, _change, context) => {
      client.setQueryData(list, context?.before)
    },
    onSettled: async (_result, _error, change) => {
      await client.invalidateQueries({ queryKey: list })
      await client.invalidateQueries({
        queryKey: query("threads.get", { id: change.id }).queryKey,
      })
    },
  })
}
