import type {
  Attributes,
  Context,
  ContextManager,
  Span,
  Tracer,
} from "@opentelemetry/api"

import { ROOT_CONTEXT, trace } from "@opentelemetry/api"

/*
 * Traces rooted in what a person did, for clients whose context does not
 * survive `await`: the browser and the native app.
 *
 * Each click (a press, in the app), each navigation, and the first load
 * starts an interaction: a root span that every request made while it lasts
 * joins as a child, carrying `traceparent` on to Argo, so one trace runs from
 * a click through every service it reached. A navigation a click caused is
 * that click's child. Neither runtime keeps context across `await`, so
 * `Interactions` is a context manager that falls back to the current
 * interaction whenever no context is active, the way Sentry's idle spans do.
 * An interaction ends half a second after its last request, ten seconds after
 * it began, when the next one starts, or when the client hides, and ends when
 * its last request did. A request that starts while no interaction lasts,
 * such as a background refetch, is a trace of its own. The client tells it
 * when requests start and finish.
 */

/** How long an interaction waits after its last request before it ends. */
const IDLE = 500

/** How long an interaction may last. */
const LIMIT = 10_000

/** One thing a person did, and the root span its requests join. */
export interface Interaction {
  readonly kind: "load" | "click" | "navigation"
  readonly span: Span
  readonly context: Context
  /** The click that caused this navigation, which ends with it. */
  readonly cause?: Interaction
  readonly started: number
  pending: number
  last?: number
  idle?: ReturnType<typeof setTimeout>
  limit?: ReturnType<typeof setTimeout>
  done: boolean
}

/**
 * The context manager that makes a request the child of the interaction
 * that caused it, and the interactions themselves.
 *
 * @remarks
 * Explicit context always wins; the current interaction only stands in for
 * none.
 */
export class Interactions implements ContextManager {
  private readonly tracer: Tracer

  private stack: Context = ROOT_CONTEXT
  private current: Interaction | undefined
  private readonly owners = new WeakMap<Span, Interaction>()

  /** Interactions start their root spans with `tracer`, named for the client. */
  constructor(tracer: Tracer) {
    this.tracer = tracer
  }

  active(): Context {
    return this.stack === ROOT_CONTEXT
      ? (this.current?.context ?? ROOT_CONTEXT)
      : this.stack
  }

  with<A extends unknown[], F extends (...args: A) => ReturnType<F>>(
    scope: Context,
    fn: F,
    thisArg?: ThisParameterType<F>,
    ...args: A
  ): ReturnType<F> {
    const previous = this.stack
    this.stack = scope
    try {
      return fn.call(thisArg, ...args)
    } finally {
      this.stack = previous
    }
  }

  bind<T>(scope: Context, target: T): T {
    if (typeof target !== "function") {
      return target
    }
    const fn = target as (...args: unknown[]) => unknown
    return ((...args: unknown[]) => this.with(scope, () => fn(...args))) as T
  }

  enable(): this {
    return this
  }

  disable(): this {
    this.stack = ROOT_CONTEXT
    return this
  }

  /**
   * Start an interaction, ending the current one unless this navigation is
   * the current click's.
   */
  begin(
    kind: Interaction["kind"],
    name: string,
    attributes: Attributes,
    options: { parent?: Context; startTime?: number; pending?: number } = {},
  ): void {
    const cause =
      kind === "navigation" && this.current?.kind === "click"
        ? this.current
        : undefined
    if (this.current && !cause) {
      this.end(this.current, "superseded")
    }

    const span = this.tracer.startSpan(
      name,
      {
        attributes: { ...attributes, "app.interaction.type": kind },
        startTime: options.startTime,
      },
      cause?.context ?? options.parent ?? ROOT_CONTEXT,
    )
    const interaction: Interaction = {
      cause,
      context: trace.setSpan(ROOT_CONTEXT, span),
      done: false,
      kind,
      pending: options.pending ?? 0,
      span,
      started: options.startTime === undefined ? performance.now() : 0,
    }
    interaction.limit = setTimeout(() => {
      this.end(interaction, "limit")
    }, LIMIT)
    this.current = interaction
    this.settle(interaction)
  }

  /** Rename the current navigation, once it knows its route. */
  name(name: string): void {
    if (this.current?.kind === "navigation") {
      this.current.span.updateName(name)
    }
  }

  /**
   * A request started: it belongs to the interaction it inherited.
   *
   * @remarks
   * The fetch instrumentation calls this inside the request's own context,
   * so the request inherited the current interaction exactly when it shares
   * its trace.
   */
  started(span: Span): void {
    const owner = this.current
    if (
      !owner ||
      span.spanContext().traceId !== owner.span.spanContext().traceId
    ) {
      return
    }
    owner.pending += 1
    clearTimeout(owner.idle)
    this.owners.set(span, owner)
  }

  /** A request, or the page load itself, finished. */
  finished(owner: Interaction | undefined): void {
    if (!owner) {
      return
    }
    owner.pending -= 1
    owner.last = performance.now()
    this.settle(owner)
  }

  owner(span: Span): Interaction | undefined {
    return this.owners.get(span)
  }

  /** The interaction the page load is, until it ends. */
  loading(): Interaction | undefined {
    return this.current?.kind === "load" ? this.current : undefined
  }

  /** End every open interaction, before the page hides. */
  hide(): void {
    if (this.current) {
      this.end(this.current, "hidden")
    }
  }

  private settle(interaction: Interaction): void {
    clearTimeout(interaction.idle)
    if (interaction.pending > 0) {
      return
    }
    interaction.idle = setTimeout(() => {
      this.end(interaction, "idle")
    }, IDLE)
  }

  /** End an interaction when its last request did, and the click behind it. */
  private end(interaction: Interaction, reason: string): void {
    if (interaction.done) {
      return
    }
    interaction.done = true
    clearTimeout(interaction.idle)
    clearTimeout(interaction.limit)
    interaction.span.setAttribute("app.interaction.end", reason)
    interaction.span.end(interaction.last ?? interaction.started)
    if (this.current === interaction) {
      this.current = undefined
    }
    if (interaction.cause) {
      interaction.cause.last = Math.max(
        interaction.cause.last ?? 0,
        interaction.last ?? interaction.started,
      )
      this.end(interaction.cause, "navigated")
    }
  }
}
