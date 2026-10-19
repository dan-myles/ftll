import { useSyncExternalStore } from "react"

/*
 * The colour scheme: dark unless `:theme light` or `:theme system` says
 * otherwise. The choice is kept in local storage and applied as the `light`
 * class on the root element, which `globals.css` switches its tokens on.
 */

/** A scheme a person can choose. */
export type Theme = "dark" | "light" | "system"

/** The schemes `:theme` accepts, in the order its completion lists them. */
export const themes: Theme[] = ["dark", "light", "system"]

const key = "theme"
const media = matchMedia("(prefers-color-scheme: light)")
const listeners = new Set<() => void>()

let theme: Theme = read()

function read(): Theme {
  const stored = localStorage.getItem(key)
  return stored === "light" || stored === "system" ? stored : "dark"
}

/** The scheme on screen, once `system` has been asked. */
export function resolved(): "dark" | "light" {
  if (theme === "system") {
    return media.matches ? "light" : "dark"
  }
  return theme
}

/** Puts the chosen scheme on the root element and tells every subscriber. */
export function apply() {
  document.documentElement.classList.toggle("light", resolved() === "light")
  for (const listener of listeners) {
    listener()
  }
}

/** Chooses a scheme, keeps it, and applies it. */
export function choose(next: Theme) {
  theme = next
  localStorage.setItem(key, next)
  apply()
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  if (listeners.size === 1) {
    media.addEventListener("change", apply)
  }
  return () => {
    listeners.delete(listener)
    if (listeners.size === 0) {
      media.removeEventListener("change", apply)
    }
  }
}

/** The scheme on screen, for what the app's own document cannot style, such as message frames. */
export function useTheme() {
  return useSyncExternalStore(subscribe, resolved)
}
