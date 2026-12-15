import { Secrets, Stack } from "alchemy"
import { Effect } from "effect"

import { Deploy, digest } from "#infra/actions/deploy.ts"
import { deployment } from "#infra/lib/stage.ts"
import { state } from "#infra/lib/state.ts"
import * as Vercel from "#infra/providers/vercel.ts"
import { name } from "#infra/site/stack.ts"

/*
 * The landing page on Vercel: the stage's project, then a prebuilt
 * deployment of `web/apps/site`. This stack never touches DNS or a custom
 * domain; `domain/index.ts` does, as a separate, approved step.
 */
export default Stack(
  name,
  {
    providers: Vercel.providers(),
    state,
    secrets: Secrets.DotEnv(),
  },
  Effect.gen(function* () {
    const { stage, project: projectName, production } = yield* deployment()
    if (production) {
      return yield* Effect.die(
        new Error(
          `Production deploys from CI (.github/workflows/web-deploy-main.yml, release/index.ts), not from ${stage} here.`,
        ),
      )
    }

    const project = yield* Vercel.Project("Site", { name: projectName })

    const release = yield* Deploy({
      projectId: project.id,
      orgId: project.accountId,
      production,
      digest: yield* digest().pipe(Effect.orDie),
      meta: {},
    })

    return {
      project: projectName,
      deployment: release.url,
    }
  }),
)
