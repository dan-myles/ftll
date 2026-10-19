import { BunRuntime } from "@effect/platform-bun"
import { State } from "alchemy/State"
import { Effect, Option, Schedule } from "effect"

import { name, port } from "#infra/backend/stack.ts"
import { generated } from "#infra/env.generated.ts"
import { state } from "#infra/lib/state.ts"

/*
 * `task dev` starts both stacks at once through Turborepo, which starts the
 * frontend only once this exits. The frontend reads the backend's persisted
 * output once, when it plans, so wait until that output points at this
 * stage's local Argo. A stage that ran in dev before already has it, since
 * the port is fixed per stage; a new stage waits for the backend's first
 * apply, and a stage last deployed to the cloud waits for the backend to
 * replace its Function URL.
 */
const ready = Effect.fn("backend.ready")(function* () {
  const env = yield* generated
  const stage = yield* Option.match(env.ALCHEMY_STAGE, {
    onNone: () =>
      Effect.die(new Error("ALCHEMY_STAGE is not set; run task dev")),
    onSome: Effect.succeed,
  })
  const api = `http://localhost:${port(stage)}`
  const store = yield* yield* State

  yield* store.getOutput({ stack: name, stage }).pipe(
    Effect.filterOrFail(
      (output) => (output as { api?: string } | undefined)?.api === api,
      () => new Error(`The backend did not serve ${api} within 15 minutes`),
    ),
    Effect.retry({ schedule: Schedule.spaced("2 seconds"), times: 450 }),
  )
  yield* Effect.log(`Backend ready at ${api}`)
})

ready().pipe(Effect.provide(state), BunRuntime.runMain)
