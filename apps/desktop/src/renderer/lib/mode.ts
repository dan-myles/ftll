import { useSyncExternalStore } from "react"

/*
 * The editing mode, read from where the focus is. Normal is the resting
 * state; insert exists only inside a text field, and command inside the `:`
 * and `/` line, whose field is marked `data-mode="command"`.
 */

/** The mode the statusline shows and the keys obey. */
export type Mode = "normal" | "insert" | "command"

/** Elements where a person is typing, which plain-key shortcuts leave alone. */
const fields = new Set(["INPUT", "SELECT", "TEXTAREA"])

/** Whether an element takes typed text, so plain keys belong to it. */
export function typing(target: EventTarget | null) {
  return (
    target instanceof HTMLElement &&
    (target.isContentEditable || fields.has(target.tagName))
  )
}

function current(): Mode {
  const { activeElement } = document
  if (!(activeElement instanceof HTMLElement)) {
    return "normal"
  }
  const named = activeElement.dataset["mode"]
  if (named === "command" || named === "normal") {
    return named
  }
  return typing(activeElement) ? "insert" : "normal"
}

function subscribe(listener: () => void) {
  document.addEventListener("focusin", listener)
  document.addEventListener("focusout", listener)
  return () => {
    document.removeEventListener("focusin", listener)
    document.removeEventListener("focusout", listener)
  }
}

/** The current mode, following the focus. */
export function useMode() {
  return useSyncExternalStore(subscribe, current)
}
