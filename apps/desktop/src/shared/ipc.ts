import type { Topic } from "#desktop/shared/events.ts"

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

/** The inbox a thread sits in: Superhuman-style split inboxes. */
export const splits = ["important", "other"] as const

/** Someone mail is from or to. */
const person = z.object({ name: z.string(), email: z.string() })

/** One conversation, as the inbox lists it. */
const thread = z.object({
  id: z.string(),
  split: z.enum(splits),
  from: person,
  subject: z.string(),
  snippet: z.string(),
  at: z.iso.datetime(),
  messages: z.int().positive(),
  unread: z.boolean(),
  starred: z.boolean(),
  label: z.string().optional(),
})

/** A thread as the renderer receives it. */
export type Thread = z.output<typeof thread>

/** The changes a person can make to one thread; omitted fields stay as they are. */
const change = z.object({
  id: z.string(),
  done: z.boolean().optional(),
  starred: z.boolean().optional(),
  unread: z.boolean().optional(),
})

/**
 * One message in a thread.
 *
 * @remarks
 * `html` is the message as its sender wrote it, untrusted: the renderer shows
 * it only inside a sandboxed frame. `text` is its plain-text form, for
 * previews and quoting.
 */
const message = z.object({
  id: z.string(),
  from: person,
  to: z.array(person),
  at: z.iso.datetime(),
  text: z.string(),
  html: z.string(),
})

/** A message as the renderer receives it. */
export type Message = z.output<typeof message>

/** A thread opened for reading: its summary and every message, oldest first. */
const conversation = z.object({ thread, messages: z.array(message) })

/** A message to send: new, or a reply when it names its thread. */
export const draft = z.object({
  to: z.array(z.email()).min(1, "Add at least one recipient."),
  cc: z.array(z.email()).optional(),
  subject: z.string().trim().min(1, "Add a subject."),
  body: z.string().trim().min(1, "Write something first."),
  thread: z.string().optional(),
})

/** A draft as a person writes it, before main has checked it. */
export type Draft = z.input<typeof draft>

/** The mailbox the app reads: an IMAP account, or the built-in sample. */
const account = z.object({
  email: z.string(),
  kind: z.enum(["imap", "sample"]),
})

/** An account as the renderer receives it. */
export type Account = z.output<typeof account>

const server = z.object({
  host: z.string().trim().min(1, "Add the server's address."),
  port: z.int().min(1).max(65_535),
  tls: z.boolean().optional(),
})

/**
 * Signing in to a mailbox over IMAP and SMTP with an app password: a known
 * provider's servers, or ones the person types in.
 */
export const login = z
  .object({
    provider: z.enum(["gmail", "icloud", "fastmail", "yahoo", "other"]),
    name: z.string().trim().optional(),
    email: z.email("Enter your email address."),
    password: z.string().trim().min(1, "Paste the app password."),
    imap: server.optional(),
    smtp: server.optional(),
  })
  .refine((value) => value.provider !== "other" || (value.imap && value.smtp), {
    message: "Add the IMAP and SMTP servers.",
    path: ["imap"],
  })

/** Where sync stands, for the status bar. */
const sync = z.object({
  state: z.enum(["idle", "syncing", "offline", "error"]),
  at: z.iso.datetime().optional(),
  message: z.string().optional(),
  pending: z.int().nonnegative(),
})

export const contract = {
  "app.info": { input: z.undefined(), output: info },
  "account.get": { input: z.undefined(), output: account.nullable() },
  "account.connect": { input: login, output: account },
  "account.sample": { input: z.undefined(), output: account },
  "account.disconnect": { input: z.undefined(), output: z.void() },
  "sync.status": { input: z.undefined(), output: sync },
  "sync.now": { input: z.undefined(), output: z.void() },
  "threads.list": { input: z.undefined(), output: z.array(thread) },
  "threads.get": {
    input: z.object({ id: z.string() }),
    output: conversation.nullable(),
  },
  "threads.update": { input: change, output: z.void() },
  "messages.send": { input: draft, output: z.void() },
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
 * A channel whose input may be left out takes it optionally, so callers
 * write `bridge.invoke("app.info")` rather than passing `undefined`.
 */
export type Args<C extends Channel> =
  undefined extends Input<C> ? [input?: Input<C>] : [Input<C>]

/** What the preload script exposes to the renderer as `window.ftll`. */
export interface Bridge {
  invoke: <C extends Channel>(
    channel: C,
    ...input: Args<C>
  ) => Promise<Output<C>>
  /** Calls `listener` with each topic main reports changed, until the returned function is called. */
  subscribe: (listener: (topic: Topic) => void) => () => void
}
