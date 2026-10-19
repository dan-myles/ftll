import { AuthProviders, ProfileStoreLive } from "alchemy/Auth"
import * as AWS from "alchemy/AWS"
import { PlatformServices } from "alchemy/Util/PlatformServices"
import { Layer } from "effect"
import * as FetchHttpClient from "effect/http/FetchHttpClient"

/*
 * Alchemy's S3 state store, for scripts that read a stack's persisted outputs
 * outside a deploy. The store needs the platform services Alchemy's CLI
 * provides. No provider authenticates here: the store reads Task's exported
 * AWS keys.
 */
const services = Layer.mergeAll(
  PlatformServices,
  FetchHttpClient.layer,
  Layer.provide(ProfileStoreLive, PlatformServices),
  Layer.succeed(AuthProviders, {}),
)

/** The stage account's state store, as `State`. */
export const state = AWS.state().pipe(Layer.provideMerge(services))
