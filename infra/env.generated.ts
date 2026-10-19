/**
 * Generated from .env.schema by Varlock. Do not edit by hand.
 */
import * as Config from "effect/Config"
import * as Effect from "effect/Effect"
import * as Redacted from "effect/Redacted"
import * as Schema from "effect/Schema"
import * as SchemaIssue from "effect/SchemaIssue"

function redactErrors<A>(config: Config.Config<A>, key: string): Config.Config<A> {
  return Config.orElse(config, () => {
    const error = new Schema.SchemaError(
      new SchemaIssue.Pointer([key], new SchemaIssue.InvalidValue({ message: "<redacted>" })),
    )
    // Config.fail is typed as Config<unknown> in this Effect release, but never succeeds.
    return Config.fail(error) as Config.Config<never>
  })
}

export const config = Config.all({
  /**
   * Region for every AWS call and Alchemy's state bucket, e.g. `us-east-1`.
   */
  "AWS_REGION": Config.String("AWS_REGION"),
  /**
   * PostHog management API and the project every deploy publishes
   * flags/manifest.json into. Each AWS account has its own project, like its
   * WorkOS environment: development credentials name the development project,
   * production credentials the production one. Runtime flag clients use Argo's
   * own project token, from the same project. The host is the region's app URL,
   * e.g. `https://us.posthog.com`.
   */
  "POSTHOG_API_HOST": Config.String("POSTHOG_API_HOST"),
  "POSTHOG_PROJECT_ID": Config.String("POSTHOG_PROJECT_ID"),
  /**
   * Personal API key with feature_flag:read and feature_flag:write, scoped to
   * POSTHOG_PROJECT_ID alone.
   */
  "POSTHOG_PERSONAL_API_KEY": redactErrors(Config.map(Config.String("POSTHOG_PERSONAL_API_KEY"), Redacted.make), "POSTHOG_PERSONAL_API_KEY"),
  /**
   * Alchemy's PlanetScale provider reads these three straight from the
   * environment, so a schema default would never reach it. The organization-level
   * service token manages the `ftll` database's branches and roles; issue one
   * per operator or store it as CI secrets.
   */
  "PLANETSCALE_ORGANIZATION": Config.String("PLANETSCALE_ORGANIZATION"),
  "PLANETSCALE_API_TOKEN_ID": redactErrors(Config.map(Config.String("PLANETSCALE_API_TOKEN_ID"), Redacted.make), "PLANETSCALE_API_TOKEN_ID"),
  "PLANETSCALE_API_TOKEN": redactErrors(Config.map(Config.String("PLANETSCALE_API_TOKEN"), Redacted.make), "PLANETSCALE_API_TOKEN"),
  /**
   * Alchemy's Axiom provider reads these two straight from the environment. A
   * personal access token and its organization id manage each stage's telemetry
   * datasets and the ingest token Argo exports with; issue one per operator or
   * store it as CI secrets.
   */
  "AXIOM_ORG_ID": Config.String("AXIOM_ORG_ID"),
  "AXIOM_TOKEN": redactErrors(Config.map(Config.String("AXIOM_TOKEN"), Redacted.make), "AXIOM_TOKEN"),
  /**
   * The notifier Polylane adds to every Axiom monitor. Production's monitors
   * name it, so a deploy keeps it instead of removing it; find its id in Axiom
   * under Monitors, Notifiers.
   */
  "AXIOM_POLYLANE_NOTIFIER_ID": Config.option(Config.String("AXIOM_POLYLANE_NOTIFIER_ID")),
  /**
   * An API key of the Hookdeck project for the deploy's AWS account, from that
   * project's Settings, Secrets page. Each account has its own project, like its
   * WorkOS environment. The Hookdeck provider declares the account's webhook
   * source and each stage's connection with it, and `task dev`'s
   * `hookdeck listen` relays the project's deliveries to your local Argo with it.
   */
  "HOOKDECK_API_KEY": redactErrors(Config.map(Config.String("HOOKDECK_API_KEY"), Redacted.make), "HOOKDECK_API_KEY"),
  /**
   * Sentry: the organization and team that own the error projects both stacks
   * declare. The token belongs to an internal integration with Project Admin and
   * Release Admin; the Sentry provider creates projects with it, and Web's build
   * uploads its source maps with it. Sentry's build plugin reads the organization
   * and token straight from the environment, so a schema default would never
   * reach it; the frontend stack sets the project beside them.
   */
  "SENTRY_ORG": Config.String("SENTRY_ORG"),
  "SENTRY_TEAM": Config.String("SENTRY_TEAM"),
  "SENTRY_AUTH_TOKEN": redactErrors(Config.map(Config.String("SENTRY_AUTH_TOKEN"), Redacted.make), "SENTRY_AUTH_TOKEN"),
  /**
   * The frontend stack sets this from its Sentry project's slug before Web's
   * build, which runs in the deploy process; never supply it.
   */
  "SENTRY_PROJECT": Config.option(Config.String("SENTRY_PROJECT")),
  /**
   * Expo: the native app's EAS project and a robot user's access token, which
   * write the account's values into the project's EAS environment the native
   * app's builds read: `production` for `prod`, `preview` for every development
   * stage in the cloud. Without both, the stacks write nothing to EAS, and
   * native builds need those values set by hand.
   */
  "EAS_PROJECT_ID": Config.option(Config.String("EAS_PROJECT_ID")),
  "EXPO_TOKEN": redactErrors(Config.option(Config.map(Config.String("EXPO_TOKEN"), Redacted.make)), "EXPO_TOKEN"),
  /**
   * The domain of the deploy's AWS account and its ACM certificate in
   * us-east-1, requested by hand. The production and staging stages serve the
   * domain itself, production redirecting `www`; every other stage serves
   * `<stage>.<APP_DOMAIN>` under a wildcard certificate, so the development
   * account sets a preview domain such as `preview.example.com` with a
   * `*.preview.example.com` certificate. Set all five domain inputs or none; a
   * local `task dev` ignores them. See docs/DEPLOYMENTS.md, "Custom domain".
   */
  "APP_DOMAIN": Config.option(Config.String("APP_DOMAIN")),
  "APP_DOMAIN_CERTIFICATE_ARN": Config.option(Config.String("APP_DOMAIN_CERTIFICATE_ARN")),
  /**
   * The Cloudflare zone holding APP_DOMAIN, where the frontend stack publishes
   * each stage's DNS records. Alchemy's Cloudflare provider reads the account id
   * and token straight from the environment; the token needs Zone, DNS, Edit on
   * that zone.
   */
  "CLOUDFLARE_ZONE_ID": Config.option(Config.String("CLOUDFLARE_ZONE_ID")),
  "CLOUDFLARE_ACCOUNT_ID": Config.option(Config.String("CLOUDFLARE_ACCOUNT_ID")),
  "CLOUDFLARE_API_TOKEN": redactErrors(Config.option(Config.map(Config.String("CLOUDFLARE_API_TOKEN"), Redacted.make)), "CLOUDFLARE_API_TOKEN"),
  /**
   * The Alchemy stage. Task exports STAGE here for every Alchemy run, and its
   * STAGE defaults to this value, then to `$USER`, so export it in your shell to
   * pick your own stage. `task dev`'s readiness probe reads it to find the
   * backend's persisted output.
   */
  "ALCHEMY_STAGE": Config.option(Config.String("ALCHEMY_STAGE")),
  /**
   * This machine's Tailscale name, such as `laptop.tail1234.ts.net`. `task dev`
   * exports it while Tailscale is connected, and the frontend stack then adds a
   * `tailnet` output: the local Router's URL on that name, which your other
   * tailnet devices can open. Never supply it.
   */
  "TAILNET_HOST": Config.option(Config.String("TAILNET_HOST")),
})

/** Loads environment values when executed, converting config failures to defects. */
export const generated = config.pipe(Effect.orDie)
