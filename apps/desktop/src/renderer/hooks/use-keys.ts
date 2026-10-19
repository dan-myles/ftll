import { useSyncExternalStore } from "react"

import { typing } from "#desktop/renderer/lib/mode.ts"

/** What a key does, given the press that triggered it. */
export type Binding = (event: KeyboardEvent) => void

/**
 * A screen's keys, named in vim's notation: `j`, `G`, `?`, `Enter`, `Space`,
 * `C-d` for Ctrl (or ⌘), `S-Tab` for Shift with a named key, and `g g` or
 * `Z Z` for a sequence typed one key after another.
 */
export type Bindings = Record<string, Binding>

/** The modifier `C-` keys use, as this platform's keyboard labels it. */
export const mod = navigator.userAgent.includes("Mac") ? "⌘" : "Ctrl"

/** How long after a prefix key its hint appears in the command line. */
const delay = 400

/** How long a key that is both a command and a prefix waits for a second key before acting alone. */
const patience = 900

/** What each sequence does, for the hint shown after its first key. */
const labels: Record<string, string> = {
  "g g": "first",
  G: "last",
  "g i": "important",
  "g o": "other",
  "g x": "open link",
  "g f": "first field",
  "d d": "trash",
  "z a": "fold",
  "z R": "unfold all",
  "z M": "fold all",
  "Z Z": "send",
  "Z Q": "discard",
}

/** The keys each prefix's hint lists, in order; `G` keeps `g g` company. */
const sequences: Record<string, string[]> = {
  g: ["g g", "G", "g i", "g o", "g x", "g f"],
  d: ["d d"],
  z: ["z a", "z R", "z M"],
  Z: ["Z Z", "Z Q"],
}

/** A sequence waiting for its next key, and what the next key could be. */
export interface Pending {
  prefix: string
  hints: { key: string; label: string }[]
}

let pending: Pending | undefined
let shown = false
let reveal: ReturnType<typeof setTimeout> | undefined
let alone: ReturnType<typeof setTimeout> | undefined
const listeners = new Set<() => void>()

function tell() {
  for (const listener of listeners) {
    listener()
  }
}

function cancel() {
  clearTimeout(reveal)
  clearTimeout(alone)
  pending = undefined
  shown = false
  tell()
}

/** A key press as a binding names it. */
function name(event: KeyboardEvent) {
  const key = event.key === " " ? "Space" : event.key
  const held = event.ctrlKey || event.metaKey ? "C-" : ""
  const shift = event.shiftKey && key.length > 1 ? "S-" : ""
  return `${held}${shift}${key}`
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

/** The sequence being typed, once it has waited long enough to deserve a hint. */
export function usePending() {
  return useSyncExternalStore(subscribe, () => (shown ? pending : undefined))
}

/**
 * Binds a screen's keys, returning a ref callback for the screen's root
 * element.
 *
 * @remarks
 * The listener sits on the document, where the browser delivers key
 * presses, so keys work wherever focus is; React 19 removes it when the
 * bindings change or the screen unmounts. Plain keys are left to a field a
 * person is typing in, which handles `Escape` and `Tab` itself; `C-` keys
 * work everywhere.
 *
 * A key that starts a sequence waits for the next one and, after 400ms,
 * shows what could follow in the command line. A key that is both a command
 * and a prefix, such as `z` in a thread, waits briefly and then acts alone.
 * `Escape` abandons a sequence; any other key that does not complete one
 * runs the prefix alone, then itself.
 */
export function useKeys(bindings: Bindings) {
  function listen(event: KeyboardEvent) {
    if (event.altKey) {
      return
    }
    const held = event.ctrlKey || event.metaKey
    if (typing(event.target) && !held) {
      return
    }

    const key = name(event)
    if (pending && key === "Escape") {
      cancel()
      event.preventDefault()
      return
    }

    const full = pending ? `${pending.prefix} ${key}` : key
    const exact = bindings[full]
    const prefix = Object.keys(bindings).some((each) =>
      each.startsWith(`${full} `),
    )

    if (prefix) {
      event.preventDefault()
      clearTimeout(reveal)
      clearTimeout(alone)
      pending = {
        prefix: full,
        hints: (sequences[full] ?? [])
          .filter((each) => each in bindings)
          .map((each) => ({
            key: each.startsWith(`${full} `)
              ? each.slice(full.length + 1)
              : each,
            label: labels[each] ?? "",
          })),
      }
      shown = false
      tell()
      reveal = setTimeout(() => {
        shown = true
        tell()
      }, delay)
      if (exact) {
        alone = setTimeout(() => {
          cancel()
          exact(event)
        }, patience)
      }
      return
    }

    if (exact) {
      cancel()
      event.preventDefault()
      exact(event)
      return
    }

    if (pending) {
      const single = bindings[pending.prefix]
      cancel()
      event.preventDefault()
      if (single) {
        single(event)
        listen(event)
      }
    }
  }

  return () => {
    document.addEventListener("keydown", listen)
    return () => {
      document.removeEventListener("keydown", listen)
      cancel()
    }
  }
}
