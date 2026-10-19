import { BunRuntime } from "@effect/platform-bun"
import { Effect, Option, Redacted, Schedule, Schema } from "effect"
import { spawnSync } from "node:child_process"

import { port } from "#infra/backend/stack.ts"
import { generated } from "#infra/env.generated.ts"

/*
 * `task dev` runs this beside both stacks once the backend is up. Every
 * machine listening on the development project's `laptops` connection gets
 * its own copy of each delivery and forwards it to its local Argo, on the
 * port its stage fixes. The Hookdeck CLI reads HOOKDECK_API_KEY from infra's
 * environment. A delivery sent while nobody listens is dropped, not queued;
 * sign-in creates the user and their Polar customer anyway.
 */
const Connections = Schema.Struct({ count: Schema.Number })

/*
 * The backend's saved output can already point at this stage's Argo from an
 * earlier run, so the backend being up does not mean it has declared the
 * connection yet. Without it, `hookdeck listen` would create a source of its
 * own and exit, so wait until the connection exists.
 */
const connected = Effect.fn("webhooks.connected")(function* (
  key: Redacted.Redacted<string>,
) {
  const response = yield* Effect.tryPromise({
    try: (signal) =>
      fetch("https://api.hookdeck.com/2026-09-01/connections?name=laptops", {
        headers: { Authorization: `Bearer ${Redacted.value(key)}` },
        signal,
      }),
    catch: () => new Error("Hookdeck API request failed; key withheld."),
  })
  const body = yield* Effect.tryPromise({
    try: (): Promise<unknown> => response.json(),
    catch: () => new Error("Hookdeck returned invalid JSON."),
  })
  const { count } = yield* Schema.decodeUnknownEffect(Connections)(body)
  if (count === 0) {
    return yield* Effect.fail(
      new Error("The backend never declared the laptops connection"),
    )
  }
})

const listen = Effect.fn("webhooks.listen")(function* () {
  const env = yield* generated
  const stage = yield* Option.match(env.ALCHEMY_STAGE, {
    onNone: () =>
      Effect.die(new Error("ALCHEMY_STAGE is not set; run task dev")),
    onSome: Effect.succeed,
  })

  yield* connected(env.HOOKDECK_API_KEY).pipe(
    Effect.retry({ schedule: Schedule.spaced("2 seconds"), times: 450 }),
  )

  const { status, error } = spawnSync(
    "hookdeck",
    ["listen", String(port(stage)), "workos", "laptops", "--output", "compact"],
    { stdio: "inherit" },
  )
  if (error) {
    return yield* Effect.die(error)
  }
  process.exitCode = status ?? 1
})

listen().pipe(BunRuntime.runMain)
