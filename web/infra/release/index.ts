import { inMemoryState, Stack } from "alchemy"
import { Config, Effect, Layer } from "effect"

import { Deploy, digest } from "#infra/actions/deploy.ts"
import { deployment } from "#infra/lib/stage.ts"
import { name } from "#infra/release/stack.ts"

/*
 * Production, as CI runs it (.github/workflows/web-deploy.yml). It owns no
 * cloud resource: the project `ftll-site` was made once by hand
 * (docs/web/DEPLOY.md, "Bootstrap") and is named here by its id, so the
 * stack never creates, adopts, changes or deletes a project. All it does is
 * build the site and deploy it to production.
 *
 * That makes it stateless on purpose. State lives in memory and is gone
 * when the run ends, so a clean runner, a lost state file, or two machines
 * deploying at once can't leave state that disagrees with Vercel. Each run
 * is one new deployment; Vercel moves production to the last one that
 * finishes, and the workflow's concurrency group makes that the newest
 * commit. The short-lived OIDC token only reaches `ftll-site` anyway.
 */
export default Stack(
  name,
  {
    providers: Layer.empty,
    state: inMemoryState(),
  },
  Effect.gen(function* () {
    const { stage, kind } = yield* deployment()
    if (kind !== "prod") {
      return yield* Effect.die(
        new Error(`The release stack deploys production only, not ${stage}.`),
      )
    }
    const projectId = yield* Config.String("VERCEL_PROJECT_ID")
    const orgId = yield* Config.String("VERCEL_ORG_ID")
    if (!projectId.startsWith("prj_") || !orgId.startsWith("team_")) {
      return yield* Effect.die(
        new Error(
          "VERCEL_PROJECT_ID must be a prj_… id and VERCEL_ORG_ID a team_… id.",
        ),
      )
    }

    const release = yield* Deploy({
      projectId,
      orgId,
      production: true,
      digest: yield* digest().pipe(Effect.orDie),
    })
    return { deployment: release.url }
  }),
)
