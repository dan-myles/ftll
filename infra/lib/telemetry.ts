import type { revision } from "#infra/lib/revision.ts"
import type { Deployment } from "#infra/lib/stage.ts"
import type { Effect } from "effect"

type Revision = Effect.Success<ReturnType<typeof revision>>

/**
 * `OTEL_RESOURCE_ATTRIBUTES` for a service a deploy ships to `here`: the
 * kind of environment and the stage itself, which tell apart everything
 * sharing an account's datasets, its version, and the commit and repository it
 * was built from, so an agent can tie a regression to a change.
 */
export function resourceAttributes(
  here: Deployment,
  shipped: Revision,
): string {
  return [
    `deployment.environment.name=${here.environment}`,
    `deployment.name=${here.stage}`,
    `service.version=${shipped.version}`,
    `vcs.ref.head.revision=${shipped.commit}`,
    `vcs.repository.url.full=${shipped.repository}`,
  ].join(",")
}

/**
 * Axiom's trace viewer for one trace in `dataset`, with `{trace_id}` where
 * the id goes. Sentry issues link here.
 *
 * @remarks
 * Axiom does not document this URL; it follows the one its trace view
 * opens. Update it here if Axiom changes it.
 */
export function traceView(organization: string, dataset: string): string {
  return `https://app.axiom.co/${organization}/trace?dataset=${encodeURIComponent(dataset)}&traceId={trace_id}`
}
