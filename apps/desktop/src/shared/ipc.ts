/*
 * The contract between the renderer and the main process.
 *
 * Every request the window can make is one entry here: a channel name, the
 * schema its input must satisfy, and the schema of what it returns. The main
 * process implements each entry (`src/main/ipc.ts`), the preload script
 * forwards calls without knowing any channel, and the renderer calls them
 * through `bridge` (`src/renderer/lib/bridge.ts`). A channel added here fails to
 * typecheck until main implements it.
 *
 * Main validates every input against its schema before a handler runs: the
 * renderer will display mail from strangers, so main treats it as untrusted.
 */
import { z } from "zod"

/** Where the app runs, for the status bar and diagnostics. */
const info = z.object({
  name: z.string(),
  version: z.string(),
  platform: z.string(),
  electron: z.string(),
})

export const contract = {
  "app.info": { input: z.undefined(), output: info },
} satisfies Record<string, { input: z.ZodType; output: z.ZodType }>

/** A request the renderer can send the main process. */
export type Channel = keyof typeof contract

/** The input a channel accepts. */
export type Input<C extends Channel> = z.input<(typeof contract)[C]["input"]>

/** The result a channel resolves with. */
export type Output<C extends Channel> = z.output<(typeof contract)[C]["output"]>

/**
 * The arguments a call to a channel takes after its name.
 *
 * @remarks
 * A channel without input takes no argument, so callers write
 * `bridge.invoke("app.info")` rather than passing `undefined`.
 */
export type Args<C extends Channel> =
  undefined extends Input<C> ? [] : [Input<C>]

/** What the preload script exposes to the renderer as `window.ftll`. */
export interface Bridge {
  invoke: <C extends Channel>(
    channel: C,
    ...input: Args<C>
  ) => Promise<Output<C>>
}
