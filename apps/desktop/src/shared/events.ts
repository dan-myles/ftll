/*
 * The change reports main pushes to the window. Kept apart from the IPC
 * contract so the preload script, which forwards them, does not bundle zod.
 */

/** The IPC channel main reports changes on. */
export const changed = "changed"

/** Something main reports changed, so the renderer refetches what shows it. */
export type Topic = "threads" | "sync" | "account"
