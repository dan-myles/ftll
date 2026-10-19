# Deployments

Alchemy declares two independent stacks inside the infra workspace:

| Entrypoint                | Stack           | Owns                                      |
| ------------------------- | --------------- | ----------------------------------------- |
| `infra/backend/index.ts`  | `ftll-backend`  | Argo Lambda image and database migrations |
| `infra/frontend/index.ts` | `ftll-frontend` | Public Router and TanStack Start website  |

Each stack declares its own AWS providers and state backend. Frontend reads
backend outputs through `infra/backend/stack.ts`. Resource declarations are inline in their stack entrypoints;
Actions stay in `infra/actions/`. Apps never import infra.
Use [setup](./SETUP.md) for onboarding, [account setup](#account-setup) for
new accounts and vendors, and [environment](./ENVIRONMENT.md) for credentials
and runtime configuration.

## Accounts and stages

`STAGE` selects the stage for each stack and its AWS account: `prod`
deploys to production, `staging` to staging, and every other stage to
development. It defaults to `$ALCHEMY_STAGE`, then to your username, so export
`ALCHEMY_STAGE` to name your personal stage; dev, deploy, and remove then share
it. Arguments after `--` pass through to native Alchemy:

```sh
task dev STAGE=feature
task dev STACK=backend STAGE=feature
task deploy STAGE=prod -- --yes
task deploy STACK=frontend STAGE=prod -- --yes
task deploy:remove STAGE=feature -- --yes
```

Deploy/remove accept `STACK=backend`, `frontend`, or `all`, defaulting to `all`.
Deploying both runs Argo then Web and stops on the first failure; removal uses
the reverse order. Individual stacks deploy and destroy independently. Dev
defaults to both: Turborepo's terminal UI runs one native Alchemy process per
stack and starts frontend once backend's persisted API URL points at its local
Argo. `STACK=backend` or `frontend` runs one stack in the current terminal, and
only then do arguments after `--` reach Alchemy.

Frontend reads the same stage's persisted backend API URL through a typed Alchemy
stack handle. Backend has no frontend dependency. Deploy backend first; frontend
fails if its output does not exist. Redeploy frontend after replacing the backend
URL. Destroy frontend before backend so no active proxy targets removed resources.

Task runs all entrypoints from `infra/`, preserving resource-relative paths.
The package scripts own deployment order and forward arguments to each stack:

```sh
bun run --cwd infra deploy:backend --stage feature
bun run --cwd infra deploy:frontend --stage feature
bun run --cwd infra deploy:all --stage feature --yes
```

`deploy` is an alias for `deploy:all`, which deploys backend then frontend and
stops if backend fails. Both receive the same CLI arguments. These package
scripts use the current AWS credentials; Task additionally exports the selected
SSO profile's credentials. Direct Alchemy calls use
`--config backend/index.ts` or `--config frontend/index.ts` from `infra/`.

Each AWS account needs Alchemy's assets bucket before its first cloud
deployment. Run `task aws:bootstrap STAGE=<stage>` once per account; it is safe
to rerun. Local `task dev` creates its emulator bucket automatically. See
[credentials and stage defaults](./ENVIRONMENT.md#accounts-stages-and-credentials).

## Local development

Follow [run your stage](./SETUP.md#5-run-your-stage).
Export the PlanetScale credentials first; the backend stack creates your stage's
branch and binds Argo's `DATABASE_URL`. See
[database lifecycle](#database-lifecycle-and-migrations).

Alchemy emulates the frontend Router in Docker. Argo runs on your machine under
`cargo lambda watch`, which the backend's dev stack starts with the stage's
environment: it emulates Lambda's runtime API on a port from 9000 to 9499 that
the stage's name picks, and rebuilds and restarts Argo in debug mode whenever its
code changes, so a change is served within seconds and no container image is
built. Argo still starts through the same Lambda adapter as in the cloud.
cargo-lambda is the release `mise.toml` pins. The first build compiles the
whole Rust workspace.
The emulated Router serves on a local port, 9500 upward, in front of Vite and
routes `/api` to the local Argo exactly as CloudFront does; open the frontend's
`url` output. `task dev` starts frontend once backend has saved that URL. When
starting stacks one at a time, start backend first, wait for its outputs, then
start frontend with the same stage, and restart frontend if the backend URL
changes.
Use safe development accounts and data.

Use distinct stages when running multiple sessions; each Router gets its own
local port. `task dev` receives the account's webhooks through
[Hookdeck](./TECHNOLOGY.md#webhooks). Remote browsers reach a local stack
[over Tailscale](./ENVIRONMENT.md#local-development-over-tailscale) or use a
deployed development stage.

Register each local origin's [WorkOS URLs](./ENVIRONMENT.md#web-build-and-runtime).
Stop development with Ctrl+C. Alchemy and Effect clean up child processes, but
persistent resources remain. Remove the exact stage with
`task deploy:remove STAGE=<stage>`.

## State

Both stacks use native `AWS.state()` defaults with separate stack identities.
State is stored at the root of
`alchemy-state-<account>-<region>-an`, including development state. There is no
custom stage lock or recovery command. Use the public native CLI for state and
profile operations:

```sh
bun run --cwd infra alchemy --help
```

Public stack outputs never contain database URLs or passwords. Keep state and
credentials out of Git.

## Database lifecycle and migrations

The PlanetScale Postgres database `ftll` was created by hand, which chose
its `PS_5` size and `us-east` region; no stack owns it. The Argo stack declares
everything on top of it for its stage:

| Stage             | Branch                                            | Schema            |
| ----------------- | ------------------------------------------------- | ----------------- |
| `prod`            | the default `main`, referenced and never declared | `ApplyMigrations` |
| `staging`         | `staging`, created empty                          | `ApplyMigrations` |
| Every other stage | the stage name, created empty                     | `PushSchema`      |

New branches take PlanetScale's defaults: a single-node `PS-DEV` in the
database's region, billed while it exists. PlanetScale Postgres branches start
empty and never copy or merge schema between each other, so Atlas brings every
branch to `db/schema.sql`. Each stage also gets two roles: an owner role that
inherits `postgres` and gives Atlas its direct URL, and an Argo role with
`pg_read_all_data` and `pg_write_all_data` whose pooled URL (PgBouncer, port 6432) becomes Argo's `DATABASE_URL`. Removing a stage deletes its branch and
roles; removing `prod` deletes only its roles, never `main` or its data.

Both schema Actions live in `infra/actions/schema.ts`. `ApplyMigrations` runs
`atlas migrate apply` with the checked-in migrations in `db/migrations`, keyed
by the digest of `atlas.sum`: an unchanged directory skips, and an
already-migrated branch is a no-op. `PushSchema` first applies the committed
migrations when the branch has no tables yet, so a new development branch has
production's column order, then runs `atlas schema apply --auto-approve` for
changes no migration holds yet. It is keyed by the digest of `atlas.sum` and
`schema.sql`, so a development branch changes only when either does,
destructive changes included. After the first deploy only the push runs,
because the push may already have made a later migration's change. The stage
picks the Action, never dev mode: `task dev STAGE=prod` still migrates.
Atlas's advisory lock serializes concurrent deployments, and a new role URL,
such as a recreated branch, runs the Action again.

Argo's Lambda reads the Action's output, so a failed schema change fails the
deployment before the Lambda updates. Diagnostics keep the failing statement and
never the connection URL. The deploy host needs the Atlas CLI, which
`task install` installs, and Docker for
`PushSchema`, which plans against a scratch Postgres, and for building Argo's
image.

## Argo's container image

Argo is Rust, deployed as an arm64 Lambda container image with 1024 MB, whose
CPU share keeps cold starts and TLS handshakes quick; Web's server Lambda is
arm64 at 1024 MB too. The backend stack
builds `docker/lambda.Dockerfile` with `SERVICE=argo`, from the repository root
trimmed to the Cargo workspace by `lambda.Dockerfile.dockerignore`, and pushes
it to an Alchemy-managed ECR repository tagged by a hash of the build inputs. An
unchanged workspace reuses the pushed image. The build stage cross-compiles
with cargo-lambda on the build machine's own platform, so an x86 CI runner
builds the arm64 image without emulation.

Switching the Lambda from the former Node.js ZIP to an image changes its package
type, which Lambda cannot update in place, so the first image deploy of each
stage replaces the function and its Function URL. Replan the frontend
afterwards so the Router follows the new URL.

`task db:migrate` applies the same migrations by hand for repair; it takes an
explicit `DATABASE_URL` from the PlanetScale dashboard or `pscale` and never
reads deployment state. See
[standalone tooling](./ENVIRONMENT.md#state-and-tooling-boundaries).

## Provider configuration

Polar products, prices, benefits, and discount codes are configured in Polar's
dashboard per environment; see [billing](./BILLING.md#configure-a-polar-environment).
Every backend deploy publishes `flags/manifest.json` to its account's PostHog
project through the `EnsureFlags` Action in `infra/actions/flags.ts`: it creates
missing flags disabled, leaves existing ones alone, and reruns only when the
flag keys or the PostHog target change (or on `--force`). Each account has its
own project, like its WorkOS environment: development credentials name the
development project and production credentials the production one, through
`POSTHOG_PROJECT_ID` and a `POSTHOG_PERSONAL_API_KEY` scoped to that project
alone with `feature_flag:read` and `feature_flag:write`. Destroying a stage
touches neither vendor.

## Cloud routing and TLS

Frontend owns one `AWS.Website.Router` distribution. `/api/*` forwards to Argo's
same-stage Function URL, and TanStack Start attaches to that Router for pages and
assets. Cloud stages use its generated HTTPS CloudFront URL, and serve their
account's [custom domain](#custom-domain) first. The Router URL exists before Web, so it can populate Web's runtime origin without a stack cycle.

Alchemy overwrites `X-Forwarded-Host` for URL origins. In the cloud, the
Function URLs set `X-Forwarded-Proto: https` themselves; CloudFront Functions
may not set that header, so only the plain-http `alchemy dev` Router injects it. Cookies, query
strings, bearer authorization, request bodies, and full paths reach Argo unchanged.
Authentication responses use `private, no-store` and the Router has zero minimum
and default cache TTLs. Lambda Function URLs remain public; forwarding headers
are routing metadata, not authorization.

Frontend outputs `url`, `callback`, and `logout`. Register the appropriate
WorkOS URLs manually before using auth; preview stages share one wildcard
registration. Validate on a disposable stage before production. See the
[environment contract](./ENVIRONMENT.md#web-build-and-runtime).

## Custom domain

Each AWS account has one domain, `APP_DOMAIN`, and every deployed stage
serves a name under it; `infra/lib/stage.ts` decides which:

| Stage                   | Serves                        | Certificate             |
| ----------------------- | ----------------------------- | ----------------------- |
| `prod`                  | `example.com`, `www` → 301    | `example.com` and `www` |
| `staging`               | its account's `APP_DOMAIN`    | that domain             |
| every development stage | `<stage>.preview.example.com` | `*.preview.example.com` |

The Router's URL, and with it Web's `APP_ORIGIN` and the WorkOS redirect,
becomes `https://<name>`; the generated CloudFront URL keeps answering. A
local `task dev` never takes a domain, and an account without `APP_DOMAIN`
keeps CloudFront's URL only. A development stage's name must be a DNS label:
up to 63 lowercase letters, digits, and inner hyphens.

The DNS lives at Cloudflare. The frontend stack publishes each name as a
DNS-only CNAME to its distribution with Alchemy's `Cloudflare.DNS.Record`, and
removing the stage deletes it. Proxying would put a second CDN, with its own
TLS, in front of CloudFront. Alchemy cannot yet validate an ACM certificate
through Cloudflare, so each account's certificate is requested once by hand
and the Router declares its domain with `dns: false`.

Once per account:

1. Request an ACM certificate in `us-east-1` in that account: production's
   for the domain and its `www` name, development's for the wildcard. Add the
   validation CNAMEs it lists in Cloudflare, DNS only, and keep them: ACM
   renews the certificate through them.

   ```sh
   aws acm request-certificate --profile ftll-prod --region us-east-1 \
     --domain-name example.com --subject-alternative-names www.example.com \
     --validation-method DNS
   aws acm request-certificate --profile ftll-dev --region us-east-1 \
     --domain-name '*.preview.example.com' --validation-method DNS
   ```

2. Create a Cloudflare API token with Zone, DNS, Edit on the zone. Give the
   account's deploys all five domain inputs: `APP_DOMAIN`,
   `APP_DOMAIN_CERTIFICATE_ARN`, `CLOUDFLARE_ZONE_ID`, `CLOUDFLARE_ACCOUNT_ID`,
   and `CLOUDFLARE_API_TOKEN`; production's as repository variables and a
   secret, development's in `infra/.env`. A deploy with only some of them
   fails before planning.
3. Register the account's [WorkOS URLs](./ENVIRONMENT.md#web-build-and-runtime)
   once: production's exact URLs, and a wildcard in the development
   environment that covers every preview.

When Alchemy ships its DNS adapters
([alchemy-run/alchemy#1888](https://github.com/alchemy-run/alchemy/pull/1888)),
`dns: Cloudflare.DNS.Adapter()` can request and validate the certificates too.

## CI delivery

Production deploys only from CI, and only when asked: pushing to `main` deploys
nothing and runs no checks. `.github/workflows/deploy-production.yml` starts
when a version tag is pushed, or when it is run on `main` from the Actions tab:

```sh
git tag v1.2.3
git push origin v1.2.3
```

It runs CI's checks on that commit first, as a reusable workflow, then runs
`task deploy STAGE=prod -- --yes`; a commit that fails its checks never
deploys. Deploys queue instead of cancelling each other, so they never overlap.
To redeploy, run the workflow again. CI itself runs on pull requests and on
demand. A tag or release that the workflow's own `GITHUB_TOKEN` creates, such
as one from the Create GitHub Release workflow, starts no deploy; push the tag
or run Deploy Production instead.

The workflow supplies every `infra/.env.schema` input under its schema name, from
GitHub repository variables and secrets, which hold production's values.

| Repository variables                          | Repository secrets                                  |
| --------------------------------------------- | --------------------------------------------------- |
| `AWS_REGION`                                  | `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`        |
| `APP_DOMAIN`, `APP_DOMAIN_CERTIFICATE_ARN`    | `CLOUDFLARE_API_TOKEN`                              |
| `CLOUDFLARE_ZONE_ID`, `CLOUDFLARE_ACCOUNT_ID` |                                                     |
| `POSTHOG_API_HOST`, `POSTHOG_PROJECT_ID`      | `POSTHOG_PERSONAL_API_KEY`                          |
| `PLANETSCALE_ORGANIZATION`                    | `PLANETSCALE_API_TOKEN_ID`, `PLANETSCALE_API_TOKEN` |
| `AXIOM_ORG_ID`                                | `AXIOM_TOKEN`                                       |
| `AXIOM_POLYLANE_NOTIFIER_ID` (optional)       |                                                     |
| `SENTRY_ORG`, `SENTRY_TEAM`                   | `SENTRY_AUTH_TOKEN`                                 |
|                                               | `HOOKDECK_API_KEY`                                  |
| `EAS_PROJECT_ID` (optional)                   | `EXPO_TOKEN` (optional)                             |

A schema change adds or removes the matching line in the deploy workflow, the
variable or secret in GitHub, and its row here.

The AWS key belongs to an IAM user in the production account that exists only
for CI, with `AdministratorAccess`, because a deploy creates IAM roles, Lambda
functions, CloudFront, ECR repositories, and S3 objects and reads Parameter
Store. Create it by hand:

```sh
export AWS_PROFILE=ftll-prod
aws iam create-user --user-name ftll-ci
aws iam attach-user-policy --user-name ftll-ci \
  --policy-arn arn:aws:iam::aws:policy/AdministratorAccess
aws iam create-access-key --user-name ftll-ci
```

Store the key's `AccessKeyId` and `SecretAccessKey` as the `AWS_ACCESS_KEY_ID`
and `AWS_SECRET_ACCESS_KEY` repository secrets, never in a file. Rotate it by
creating a second key, updating both secrets, then deleting the old key.

Before CI's first run, bootstrap the account and store production's app
secrets from a laptop, as [AWS organization](#aws-organization) shows, and set
the domain's certificate and DNS from [custom domain](#custom-domain); the
first tag or manual run then deploys production.

### Pull request previews

`.github/workflows/preview.yml` gives every pull request from this repository
its own stage, `pr-<number>`, in the Development account: Argo, Web, and a
PlanetScale branch, at `https://pr-<number>.<APP_DOMAIN>`. Opening a pull
request or pushing to it deploys the stage, and closing or merging it removes
the stage. The pull request links the stage's URL as its `preview`
deployment. Pushes to one pull request queue rather than cancel each other,
so Alchemy never stops halfway through a deploy. Pull requests from forks get
no stage: their workflows see no secrets.

The workflow passes the same inputs as production's, from the `preview`
GitHub environment, which holds the Development account's values under the
same names and overrides the repository's: `AWS_REGION`, an access key for a
CI user created in the Development account as above, `APP_DOMAIN` and its
certificate (`preview.example.com`), and the development PlanetScale, Axiom,
PostHog, Sentry, Hookdeck, and Cloudflare credentials. Leave
`AXIOM_POLYLANE_NOTIFIER_ID` out; only production declares monitors. Preview
stages sign in through the Development WorkOS environment's preview wildcard,
so no stage needs a registration of its own.

With `EAS_PROJECT_ID` set, the stage's deploy is followed by the native app's
preview build, one leg per platform in the `EAS_PLATFORMS` variable, a JSON
list that defaults to `["android","ios"]`; set `["android"]` until iOS is set
up. Each leg runs `apps/native/.eas/workflows/preview-<platform>.yml` on EAS
with `EXPO_TOKEN`, against the stage's origin. EAS reuses a native build whose
fingerprint matches and repacks it with the pull request's JavaScript, so most
pushes skip a native build. Each platform keeps one comment on the pull
request current, linking the build to install on a phone, whose page shows a
QR code to scan. Preview builds are ad hoc: Android installs the APK
anywhere, and iOS only on registered devices. Closing the pull request leaves
nothing behind on EAS but its builds.

## Runtime verification before shipping

Static compilation is not evidence of a working deployment. Verify production and dev
DNS/TLS, public pages, `/api/v1`, SSR origins, WorkOS sign-in/callback/sign-out,
multiple cookies, CSRF rejection, signed and unsigned webhook deliveries, binary
request integrity, and private response isolation across two sessions.

Deploy twice to establish stable roles and no migration rerun. On staging,
confirm a deliberately failing migration blocks the Lambda update, then remove
that verification change. Exercise distinct stages, Ctrl+C cleanup,
standalone `task db:migrate` with an explicit `DATABASE_URL`, and disposable-stage removal.
Run the Polar purchase, GitHub invitation, and refund check in
[billing](./BILLING.md#configure-a-polar-environment). Do not claim provider/auth flows passed unless
they were actually exercised.

## Before real traffic

This is a template: it ships without rate limiting. Before launch, or once
traffic grows:

- Add a rate-based AWS WAF rule to the frontend Router's distribution, at
  least for `/api/v1/signals/*`, the client telemetry relay, which anyone can
  post to. CloudFront's flat-rate plans include WAF, rate limiting, and bot
  protection without per-request charges.
- Make CloudFront add a secret origin header that Argo and Web require. Both
  Lambdas answer their Function URLs directly, so without it a caller can skip
  CloudFront and any rule on it.

See [telemetry](./TELEMETRY.md#before-real-traffic).

## Runtime origin and configuration

Web receives `APP_ORIGIN` from its Router's `url`, in cloud and under `alchemy
dev`. The frontend stack binds `WORKOS_REDIRECT_URI` from the same URL. Argo computes public URLs from
request metadata and has no frontend origin or callback environment variable.
Choose distinct Alchemy stages for simultaneous worktrees. See the
[environment runbook](./ENVIRONMENT.md#web-build-and-runtime).

## Account setup

Developers follow [setup](./SETUP.md) once these accounts exist. This is how
to create them, and to add an account, environment, or vendor later.

### AWS organization

FTLL has its own AWS Organization. Organizations and IAM Identity Center
stay in the management account, and every account sits at the organization
root:

| Account          | ID                         | Root email                    |
| ---------------- | -------------------------- | ----------------------------- |
| FTLL             | `<management-account-id>`  | `aws@example.com`             |
| FTLL Production  | `<production-account-id>`  | `aws+production@example.com`  |
| FTLL Development | `<development-account-id>` | `aws+development@example.com` |

Name accounts in title case, `<App> <Environment>`, with the root email
`<app>+<environment>@<your-domain>`. No application resources or secrets
belong in the management account.

Identity Center signs people in through the
[AWS access portal](https://ftll.awsapps.com/start/) (`us-east-1`),
following SST's account setup: one `AdministratorAccess` permission set with a
12-hour session, assigned to each developer on every account they need. A new
account needs that assignment before anyone can reach it. CI deploys
production with an IAM user's access key instead; see [CI delivery](#ci-delivery).

Each account then needs Alchemy's assets bucket and its application secrets,
once:

```sh
task aws:login STAGE=<stage>
task aws:bootstrap STAGE=<stage>
task aws:secrets STAGE=<stage>
```

In `task aws:secrets`, confirm the displayed account, then choose **Fill
missing values** and enter the account's vendor environment's keys. The
[secret inventory](./ENVIRONMENT.md#secret-shape) is authoritative.

### Vendors

Each AWS account pairs with one environment at every vendor: Development with
each vendor's development side, Production with its production side. Local
deploy credentials hold Development's; GitHub's repository variables and
secrets hold Production's.

**WorkOS.** Configure a web application and a native application in each
environment; [applications](https://workos.com/docs/authkit/applications) in
one environment share its users. Store the web application's client ID and API
key, the native application's client ID as `WORKOS_NATIVE_CLIENT_ID`, the
cookie name (`wos-session`), and a random cookie password of at least 32
characters with `task aws:secrets`. Register each origin's
callback, login, logout return, and homepage URLs from
[the web environment contract](./ENVIRONMENT.md#web-build-and-runtime):
production's domain exactly, and in Development `http://localhost:*` plus the
preview wildcard. Argo's sign-out clears the app cookie and redirects through
[WorkOS logout](https://workos.com/docs/reference/authkit/logout) back to the
application's root URL, so register that as a logout redirect for each origin.
The native application registers its variants' URL schemes instead, listed in
[the native app's environment](./ENVIRONMENT.md#native-app).

**Hookdeck.** Webhooks arrive through [Hookdeck](./TECHNOLOGY.md#webhooks).
Create a project per account, such as `Development`. Put one of its API keys
in the deploy credentials as `HOOKDECK_API_KEY`, and store its signing secret,
from the project's Settings, Secrets page, as `HOOKDECK_SIGNING_SECRET` with
`task aws:secrets`. Nothing is registered by hand: the account's first deploy
or `task dev` creates the project's `workos` source, registers it as the
WorkOS environment's webhook endpoint for `user.created`, `user.updated`, and
`user.deleted`, and has it verify WorkOS's signature. Every stage of the
account, a running `task dev` included, then receives every delivery. A user
becomes a Polar customer at whichever comes first, `user.created` or their
first sign-in to the stage; see [billing](./BILLING.md#customers).

**PlanetScale.** The Postgres database `ftll` in the `ftll`
organization was created by hand; the stacks never create or size it. Create
an organization-level service token that can manage its branches and roles,
for `PLANETSCALE_API_TOKEN_ID` and `PLANETSCALE_API_TOKEN`, and a separate
pair for CI. See [database lifecycle](#database-lifecycle-and-migrations).

**Axiom.** Create an organization per account and a personal access token in
it that can create datasets and API tokens, for `AXIOM_TOKEN`, with the
organization's id as `AXIOM_ORG_ID`. The account's first deploy creates its
pair of datasets, which all its stages share. Once Polylane is connected to
production's Axiom, set its notifier's id as the repository variable
`AXIOM_POLYLANE_NOTIFIER_ID`, so production's monitors keep it; see
[telemetry](./TELEMETRY.md).

**Polar.** Create the organization, products, and GitHub connection following
[billing setup](./BILLING.md#configure-a-polar-environment): the sandbox for
Development, production for Production.

**PostHog.** Create a project per account. For each, create a personal API key
with `feature_flag:read` and `feature_flag:write` scoped to that project
alone, and set it and the project's ID as `POSTHOG_PERSONAL_API_KEY` and
`POSTHOG_PROJECT_ID` in that account's deploy credentials. Store the project's
token and host (`https://us.i.posthog.com`) with `task aws:secrets`. Every
deploy creates each manifest flag in its project, disabled. When changing
projects, update the runtime token and host and the management project and
host together; see [secret ownership](./ENVIRONMENT.md#secret-shape).

**Sentry.** Create the `ftll` organization, a `ftll` team that owns
this product's projects, and an internal integration with Project Admin,
Release Admin, and Organization Read, for `SENTRY_ORG=ftll`,
`SENTRY_TEAM=ftll`, and `SENTRY_AUTH_TOKEN`. The first development deploy
creates `ftll-argo-development`, `ftll-web-development`, and
`ftll-native-development`, which every development stage shares, and the first
production deploy creates `ftll-argo`, `ftll-web`, and `ftll-native`. Configure production's alerts in Sentry,
where Polylane adds its action to each issue alert.

**Expo.** Optional, until the native app is built in the cloud. Create an
Expo organization and, with `task dev` run once for a stage, the app's EAS
project with `task native:eas -- init`; put the project's ID in
`apps/native/.env.schema` as `EAS_PROJECT_ID`'s default. Create a robot user
with the Developer role and its access token. Pass both to deploys as
`EAS_PROJECT_ID` and `EXPO_TOKEN`: the frontend stack then writes each
account's values into the project's EAS environments (see
[the native app's environment](./ENVIRONMENT.md#native-app)). iOS builds
installed outside the App Store need an Apple Developer Program membership,
an App Store Connect API key stored in EAS, and each tester's device
registered with `task native:eas -- device:create`.

**Cloudflare and certificates.** Follow [custom domain](#custom-domain).

### Adding staging

Create `FTLL Staging` as in [AWS organization](#aws-organization), add a
`ftll-staging` profile beside the others in `~/.aws/config`, and give it
its own vendor environments, like Development and Production: a WorkOS
environment, a Polar organization, a Hookdeck project, a PostHog project, and
an Axiom organization (`ftll-staging-*` datasets and `-staging` Sentry
projects follow from the stage). Store its secrets as above, then deploy it:

```sh
task aws:login STAGE=staging
task aws:bootstrap STAGE=staging
task aws:secrets STAGE=staging
task deploy STAGE=staging -- --yes
```
