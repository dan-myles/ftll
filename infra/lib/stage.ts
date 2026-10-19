import { ALCHEMY_DEV } from "alchemy"
import { Stage } from "alchemy/Stage"
import { Effect } from "effect"

/*
 * Every decision a stack makes about where it runs reads this one
 * description, so "what happens in dev and what happens in prod" lives here
 * and nowhere else:
 *
 * | Stage                  | Account     | Local | Schema            | Site                          |
 * | ---------------------- | ----------- | ----- | ----------------- | ----------------------------- |
 * | `prod`                 | production  | no    | migrations        | `APP_DOMAIN`, `www` redirects |
 * | `staging`              | staging     | no    | migrations        | `APP_DOMAIN`                  |
 * | any other, deployed    | development | no    | `schema.sql` push | `<stage>.<APP_DOMAIN>`        |
 * | any, under `task dev`  | its stage's | yes   | `schema.sql` push | `localhost`, the emulated Router |
 *
 * Deployed stages without APP_DOMAIN keep CloudFront's generated URL only.
 */

/**
 * The AWS account a stage deploys to, which also names the vendor
 * environments its stages share: Axiom organization and datasets, Sentry
 * projects, PostHog project, WorkOS environment, Polar organization, and
 * Hookdeck project.
 *
 * @remarks
 * Task picks the stage's AWS profile by the same rule.
 */
export type Account = "production" | "staging" | "development"

/**
 * Where a stack runs: its stage, that stage's account, and whether it runs
 * on this machine under `alchemy dev` or in the cloud.
 */
export interface Deployment {
  /** The Alchemy stage: `prod`, `staging`, `pr-12`, or a developer's own. */
  readonly stage: string
  /**
   * The stage as lowercase letters, digits, and hyphens, for resource names
   * and the stage's DNS label.
   */
  readonly slug: string
  /** The AWS account the stage deploys to. */
  readonly account: Account
  /**
   * `alchemy dev` on this machine: Argo runs under cargo-lambda, the Router is
   * emulated on `localhost`, and no compute is deployed.
   */
  readonly local: boolean
  /**
   * Staging and production apply the committed migrations; every other
   * stage, local or deployed, pushes `schema.sql`. The stage decides, never
   * local mode.
   */
  readonly release: boolean
  /**
   * OpenTelemetry's `deployment.environment.name`: `development` for a local
   * run, `preview` for a pull request's stage (`pr-<number>`), or else the
   * account.
   */
  readonly environment: "production" | "staging" | "preview" | "development"
}

/** The account `stage` deploys to; every unnamed stage is development. */
function accountOf(stage: string): Account {
  if (stage === "prod") {
    return "production"
  }
  if (stage === "staging") {
    return "staging"
  }
  return "development"
}

/** A local run, a pull request's preview, or else the account itself. */
function environmentOf(
  stage: string,
  local: boolean,
): Deployment["environment"] {
  if (local) {
    return "development"
  }
  if (/^pr-\d+$/u.test(stage)) {
    return "preview"
  }
  return accountOf(stage)
}

/** Describes the stage this stack runs at; see {@link Deployment}. */
export const deployment = Effect.fn("stage.deployment")(function* () {
  const stage = yield* Stage
  const local = yield* ALCHEMY_DEV
  const account = accountOf(stage)

  return {
    stage,
    slug: stage.toLowerCase().replaceAll(/[^a-z0-9-]/gu, "-"),
    account,
    local,
    release: account !== "development",
    environment: environmentOf(stage, local),
  } satisfies Deployment
})
