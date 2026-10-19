import type { Topic } from "#desktop/shared/events.ts"
import type { Channel, Output } from "#desktop/shared/ipc.ts"
import type { z } from "zod"

import { BrowserWindow, ipcMain } from "electron"

import { changed } from "#desktop/shared/events.ts"
import { contract } from "#desktop/shared/ipc.ts"

/** The input a channel's handler receives, after its schema has parsed it. */
type Parsed<C extends Channel> = z.output<(typeof contract)[C]["input"]>

/** One implementation for every channel in the contract. */
export type Handlers = {
  [C in Channel]: (input: Parsed<C>) => Output<C> | Promise<Output<C>>
}

/**
 * Answers the renderer's requests, parsing each input against its channel's
 * schema before the handler sees it. A request that fails to parse rejects in
 * the renderer with the schema's error.
 */
export function serve(handlers: Handlers) {
  for (const channel of Object.keys(contract) as Channel[]) {
    const { input } = contract[channel]
    // The mapped type pairs each handler with its channel; TypeScript cannot
    // follow that correlation through a loop variable.
    const handle = handlers[channel] as (input: unknown) => unknown

    ipcMain.handle(channel, (_event, raw: unknown) => handle(input.parse(raw)))
  }
}

/** Tells every window that something changed, so it refetches what shows it. */
export function notify(topic: Topic) {
  for (const window of BrowserWindow.getAllWindows()) {
    window.webContents.send(changed, topic)
  }
}
