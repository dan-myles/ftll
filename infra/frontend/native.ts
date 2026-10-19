import type { Outputs } from "#infra/frontend/stack.ts"

import { BunRuntime } from "@effect/platform-bun"
import { State } from "alchemy/State"
import { Console, Effect, Option } from "effect"

import { generated } from "#infra/env.generated.ts"
import { name } from "#infra/frontend/stack.ts"
import { revision } from "#infra/lib/revision.ts"
import { state } from "#infra/lib/state.ts"

/*
 * Prints the native app's environment for this stage as `KEY=value` lines,
 * for the clients that build it outside the stacks: `task native` and the
 * pull request preview build. The origin is the stage's tailnet URL when its
 * local Router is on a tailnet, so phones reach it, and otherwise the
 * Router's URL, local or in the cloud. It reads the last persisted outputs,
 * so it names wherever the stage last ran; it fails when the stage never has.
 * The release is the commit being built, `-dirty` with local changes.
 */
const native = Effect.fn("frontend.native")(function* () {
  const env = yield* generated
  const stage = yield* Option.match(env.ALCHEMY_STAGE, {
    onNone: () =>
      Effect.die(new Error("ALCHEMY_STAGE is not set; run through task")),
    onSome: Effect.succeed,
  })
  const store = yield* yield* State

  const output = (yield* store.getOutput({ stack: name, stage })) as
    | Outputs
    | undefined
  if (!output) {
    return yield* Effect.die(
      new Error(`Stage ${stage} has no frontend yet; run task dev first`),
    )
  }
  const shipped = yield* revision().pipe(Effect.orDie)

  yield* Console.log(
    [
      `APP_ORIGIN=${output.tailnet ?? output.url}`,
      `APP_RELEASE=${shipped.version}`,
      `SENTRY_DSN=${output.native.dsn}`,
      `SENTRY_ENVIRONMENT=${stage}`,
      `TRACE_VIEW_URL=${output.native.traceView}`,
    ].join("\n"),
  )
})

native().pipe(Effect.provide(state), BunRuntime.runMain)
