import { useSyncExternalStore } from "react"

/*
 * What the command line says, and what `z` takes back.
 *
 * Every undoable action is pushed here with the line that announces it:
 * `done  Lunch? · Theo Park` with `z undo` on the right. `z` runs the most
 * recent one's undo and confirms with the inverse verb; `:redo` reverses
 * that. A send waits here with its countdown until the last tick fades, when
 * it can no longer be taken back and leaves the stack.
 */

/** A line in the command line: a verb, what it applied to, and context. */
export interface Toast {
  verb: string
  object?: string
  context?: string
  /** Shown as reverse video ` error ` with the message after it. */
  error?: boolean
  /** When the action becomes final, drawn as draining ticks. */
  until?: number
  /** Whether `z undo` is offered on the right. */
  undo?: boolean
}

/** An action that can be taken back. */
export interface Action {
  toast: Toast
  undo: () => void
  redo?: () => void
}

/** A yes/no question the command line asks, answered with `y` or `n`. */
export interface Question {
  text: string
  yes: () => void
}

interface State {
  toast?: Toast
  question?: Question
  /** Seconds before a counted-down action is final. */
  left: number
}

/** How long an announcement stays, unless another replaces it. */
const stay = 8000

let state: State = { left: 0 }
let stack: Action[] = []
let redos: Action[] = []
let timer: ReturnType<typeof setTimeout> | undefined
let ticker: ReturnType<typeof setInterval> | undefined
const listeners = new Set<() => void>()

function set(next: State) {
  state = next
  for (const listener of listeners) {
    listener()
  }
}

function settle() {
  clearTimeout(timer)
  clearInterval(ticker)
  timer = undefined
  ticker = undefined
}

/** Says something in the command line until the next announcement or eight seconds. */
export function say(toast: Toast) {
  settle()
  const left = () =>
    Math.max(0, Math.floor(((toast.until ?? 0) - Date.now()) / 1000))
  set({ ...state, toast, left: left() })
  if (toast.until) {
    // The ticks drain once a second.
    ticker = setInterval(() => set({ ...state, left: left() }), 250)
    timer = setTimeout(() => {
      stack = stack.filter((action) => action.toast !== toast)
      clear()
    }, toast.until - Date.now())
    return
  }
  timer = setTimeout(clear, stay)
}

/** Takes the announcement away. */
export function clear() {
  settle()
  if (state.toast) {
    set({ ...state, toast: undefined })
  }
}

/** Does something that can be taken back, announcing it unless `quiet`. */
export function act(action: Action, options?: { quiet?: boolean }) {
  const entry = { ...action, toast: { ...action.toast, undo: true } }
  stack = [...stack, entry]
  redos = []
  if (!options?.quiet) {
    say(entry.toast)
  }
}

/** Takes back the most recent action and confirms with the inverse verb. */
export function undo() {
  const action = stack.at(-1)
  if (!action) {
    say({ verb: "nothing to undo" })
    return
  }
  stack = stack.slice(0, -1)
  if (action.redo) {
    redos = [...redos, action]
  }
  action.undo()
  say({
    verb: inverse(action.toast.verb),
    object: action.toast.object,
    context: action.toast.context,
  })
}

/** Does again what `z` took back. */
export function redo() {
  const action = redos.at(-1)
  if (!action?.redo) {
    say({ verb: "nothing to redo" })
    return
  }
  redos = redos.slice(0, -1)
  stack = [...stack, action]
  action.redo()
  say({ ...action.toast, undo: true })
}

/** What taking an action back is called. */
function inverse(verb: string) {
  const inverses: Record<string, string> = {
    done: "restored",
    read: "unread",
    sent: "unsent",
    starred: "unstarred",
    unstarred: "starred",
  }
  return inverses[verb] ?? `un${verb}`
}

/** Asks a question whose `y` runs `yes`; `n` or Escape drops it. */
export function ask(text: string, yes: () => void) {
  settle()
  set({ left: 0, question: { text, yes } })
}

/** Answers the question, running it if `yes`. */
export function answer(yes: boolean) {
  const { question } = state
  set({ ...state, question: undefined })
  if (yes) {
    question?.yes()
  }
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

/** What the command line should say right now. */
export function useLine() {
  return useSyncExternalStore(subscribe, () => state)
}
