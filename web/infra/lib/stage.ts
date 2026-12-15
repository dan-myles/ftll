import { Stage } from "alchemy"
import { Effect } from "effect"

import { PROJECT } from "#infra/lib/config.ts"

/**
 * - `prod`: the public site, Vercel production on {@link PROJECT}, and the
 *   only stage that may own ftll.io.
 * - `preview`: a shared check before prod, in its own project.
 * - anything else (Alchemy's default is `live_$USER`): a personal stage, in
 *   its own project.
 */
export type Kind = "prod" | "preview" | "personal"

export interface Deployment {
  readonly stage: string
  readonly kind: Kind
  /** The stage's Vercel project; every stage owns one, so destroy stays inside it. */
  readonly project: string
  /** Whether the stage deploys to its project's production target. */
  readonly production: boolean
}

const kindOf = (stage: string): Kind => {
  if (stage === "prod") {
    return "prod"
  }
  if (stage === "preview") {
    return "preview"
  }
  return "personal"
}

/** Vercel project names: lowercase letters, digits and inner hyphens, at most 100. */
const slug = (stage: string) =>
  stage
    .toLowerCase()
    .replaceAll(/[^a-z0-9-]+/gu, "-")
    .replaceAll(/^-+|-+$/gu, "")

export const deployment = Effect.fn("stage.deployment")(function* () {
  const stage = yield* Stage
  const kind = kindOf(stage)
  const project = kind === "prod" ? PROJECT : `${PROJECT}-${slug(stage)}`
  if (project.length > 100 || project.endsWith("-")) {
    return yield* Effect.die(
      new Error(`Stage ${stage} can't name a Vercel project (${project}).`),
    )
  }
  return {
    stage,
    kind,
    project,
    production: kind === "prod",
  } satisfies Deployment
})
