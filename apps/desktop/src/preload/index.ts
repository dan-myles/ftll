import type { Topic } from "#desktop/shared/events.ts"
import type { Bridge } from "#desktop/shared/ipc.ts"
/*
 * The preload script runs in the window before the renderer, with access to
 * Electron's IPC. It exposes `window.ftll`: one generic `invoke` for requests
 * and one `subscribe` for main's change reports. It knows no channel itself:
 * the contract types each call, and main validates it.
 */
import type { IpcRendererEvent } from "electron"

import { contextBridge, ipcRenderer } from "electron"

import { changed } from "#desktop/shared/events.ts"

const bridge: Bridge = {
  // Electron prefixes a failed handler's message with the channel; the
  // renderer shows these messages to people, so they arrive as main wrote them.
  invoke: async (channel, ...input) => {
    try {
      return await ipcRenderer.invoke(channel, ...input)
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error)
      throw new Error(
        message.replace(
          /^Error invoking remote method '[^']+': (?:\w*Error: )?/u,
          "",
        ),
        { cause: error },
      )
    }
  },
  subscribe: (listener) => {
    const handler = (_event: IpcRendererEvent, topic: Topic) => listener(topic)
    ipcRenderer.on(changed, handler)
    return () => ipcRenderer.removeListener(changed, handler)
  },
}

contextBridge.exposeInMainWorld("ftll", bridge)
