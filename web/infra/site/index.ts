import { Secrets, Stack } from "alchemy"
import * as RemovalPolicy from "alchemy/RemovalPolicy"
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
    const { project: projectName, production } = yield* deployment()

    // The production project is protected: no plan may delete or replace it.
    const project = yield* Vercel.Project("Site", { name: projectName }).pipe(
      production ? RemovalPolicy.protect() : RemovalPolicy.destroy(),
    )

    const release = yield* Deploy({
      projectId: project.id,
      accountId: project.accountId,
      production,
      digest: yield* digest().pipe(Effect.orDie),
    })

    return {
      project: projectName,
      deployment: release.url,
      ...(production && { url: `https://${projectName}.vercel.app` }),
    }
  }),
)
