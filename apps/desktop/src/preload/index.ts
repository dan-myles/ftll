import type { Bridge } from "#desktop/shared/ipc.ts"

/*
 * The preload script runs in the window before the renderer, with access to
 * Electron's IPC. It exposes one generic `invoke` as `window.ftll` and knows
 * no channel itself: the contract types each call, and main validates it.
 */
import { contextBridge, ipcRenderer } from "electron"

const bridge: Bridge = {
  invoke: (channel, ...input) => ipcRenderer.invoke(channel, ...input),
}

contextBridge.exposeInMainWorld("ftll", bridge)
