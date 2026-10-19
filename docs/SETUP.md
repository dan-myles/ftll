# Developer setup

The path for a developer joining FTLL: get access, install, run your own
stage, check it works, then work day to day and ship. The accounts and vendors
already exist. Creating them for a new AWS organization or vendor is
[account setup](./DEPLOYMENTS.md#account-setup).

## 1. Get access

Ask a maintainer for:

| Access                                          | What it's for                                                  |
| ----------------------------------------------- | -------------------------------------------------------------- |
| The GitHub repository                           | The source and CI                                              |
| An IAM Identity Center user on FTLL Development | Running your stage                                             |
| The Development deploy credentials              | Your `infra/.env`, in [part 4](#4-add-your-deploy-credentials) |
| The vendor dashboards below, as you need them   | Seeing what your stage does                                    |

Every vendor has a Development side, which every development stage shares, and
a Production side, which only CI deploys to:

| Vendor      | What it does                   | Development                   | Production                     |
| ----------- | ------------------------------ | ----------------------------- | ------------------------------ |
| AWS         | Hosts Argo, Web, and the CDN   | FTLL Development account      | FTLL Production account        |
| PlanetScale | Postgres                       | One branch per stage          | The `main` branch              |
| WorkOS      | Sign-in and users              | Development environment       | Production environment         |
| Polar       | Checkout and repository access | Sandbox organization          | Production organization        |
| Hookdeck    | Relays WorkOS webhooks         | Development project           | Production project             |
| PostHog     | Feature flags                  | Development project           | Production project             |
| Axiom       | Traces and logs                | `ftll-development-*` datasets | `ftll-production-*`            |
| Sentry      | Error issues                   | `ftll-*-development` projects | `ftll-argo`, `-web`, `-native` |
| Cloudflare  | DNS for `example.com`          | `*.preview.example.com`       | `example.com`                  |
| Expo        | Native app builds (optional)   | The `preview` EAS environment | The `production` one           |

## 2. Install

Install three tools by hand: Git, [Task](https://taskfile.dev/installation/),
and [Docker](https://docs.docker.com/get-started/get-docker/). On Linux, add
yourself to the `docker` group with `sudo usermod -aG docker $USER`, then log
out and back in. Start Docker, then:

```sh
git clone <your repository URL>
cd <repository>
task install
task doctor
```

`task install` downloads [mise](https://mise.jdx.dev), checked against the
checksum the Taskfile pins, and mise installs every other tool at its pinned
version: Bun from `package.json`, Rust from `rust-toolchain.toml`, and Atlas,
the AWS CLI, cargo-lambda, the Hookdeck CLI, oasdiff, and the Rust checks'
Cargo tools from `mise.toml`. Every task puts mise's shims first on its PATH,
so tools you installed globally stay untouched. It then installs the workspace
dependencies and generates environment bindings; it needs no credentials.

`task doctor` checks Git, Task, the pinned tools, Docker, your AWS sign-in,
and every deploy input. Each failure names its fix. Run it again after each
part below; it needs only Bash, so `bash scripts/doctor.sh` works before
`task install` too.

To use the pinned tools in your own shell, put `~/.local/share/mise/shims`
first on your PATH and trust the checkout once with
`~/.local/share/mise/bootstrap/<version>/mise trust`, or install mise yourself
and [activate it](https://mise.jdx.dev/getting-started.html). In a linked
worktree, run `task install FROZEN=true` to install exactly what `bun.lock`
and `mise.lock` record.

`.mcp.json` and `.codex/config.toml` configure the same MCP servers for coding
agents: Paper, PostHog, Context7, and Playwright. Keep them in step. Paper
must be running on port `29979`.

## 3. Sign in to AWS

Add the profiles to `~/.aws/config`. Tasks pick one from `STAGE`:
`ftll-prod` for `prod`, `ftll-dev` for every other stage.

```ini
[sso-session ftll]
sso_start_url = https://ftll.awsapps.com/start/
sso_region = us-east-1
sso_registration_scopes = sso:account:access

[profile ftll-dev]
sso_session = ftll
sso_account_id = <development-account-id>
sso_role_name = AdministratorAccess
region = us-east-1

[profile ftll-prod]
sso_session = ftll
sso_account_id = <production-account-id>
sso_role_name = AdministratorAccess
region = us-east-1
```

```sh
task aws:login
aws sts get-caller-identity --profile ftll-dev
```

`task aws:login` prints a verification URL and a short code; approve it from
any signed-in browser, so it works over SSH too. One sign-in covers every
profile for 12 hours. You need the production profile only to prepare the
Production account; deploying it is CI's job. Never store AWS access keys in
the repository or an env file.

## 4. Add your deploy credentials

Alchemy reads the vendor credentials it deploys with from `infra/.env`, which
is gitignored. Create it with the Development values a maintainer gives you:

```sh
AWS_REGION=us-east-1
PLANETSCALE_ORGANIZATION=ftll
PLANETSCALE_API_TOKEN_ID=
PLANETSCALE_API_TOKEN=
AXIOM_ORG_ID=                 # the Development organization
AXIOM_TOKEN=
SENTRY_ORG=ftll
SENTRY_TEAM=ftll
SENTRY_AUTH_TOKEN=
POSTHOG_API_HOST=https://us.posthog.com
POSTHOG_PROJECT_ID=           # the development project
POSTHOG_PERSONAL_API_KEY=
HOOKDECK_API_KEY=             # the Development project

# Only for preview stages (part 8): all five or none.
APP_DOMAIN=preview.example.com
APP_DOMAIN_CERTIFICATE_ARN=
CLOUDFLARE_ZONE_ID=
CLOUDFLARE_ACCOUNT_ID=
CLOUDFLARE_API_TOKEN=
```

[Deployment configuration](./ENVIRONMENT.md#deployment-configuration)
describes each key. The application's own secrets, such as WorkOS and Polar
keys, already live in the Development account's Parameter Store, and every
stage reads them from there. `task aws:secrets` browses and changes them; see
[secret shape](./ENVIRONMENT.md#secret-shape).

## 5. Run your stage

```sh
task dev
```

This starts your personal stage, named after your username or
`$ALCHEMY_STAGE`, with Argo and Web in their own panes of Turborepo's terminal
UI. The first run takes several minutes:

- The backend creates your PlanetScale branch, applies the committed
  migrations, then pushes `db/schema.sql` on top.
- cargo-lambda compiles the whole Rust workspace, then rebuilds Argo within
  seconds on every change.
- Web starts once the backend has saved its local URL, and Hookdeck starts
  relaying the Development project's webhooks to your Argo.

Open the frontend's `url` output, `http://localhost:9500` or the next free
port. Alchemy's Router routes `/api` to your Argo exactly as CloudFront does in
the cloud. With Tailscale connected, the `tailnet` output opens the same stack
from your other devices, after a one-time
[WorkOS registration](./ENVIRONMENT.md#local-development-over-tailscale).

Ctrl+C stops the processes; your branch and stage state remain for the next
run. `task deploy:remove STAGE=<stage>` deletes them. Use a separate `STAGE`
for each worktree you run at once. [Local development](./DEPLOYMENTS.md#local-development)
has the details.

## 6. Check it works

- The page loads, and `/api/v1/products` shows the Polar sandbox prices.
- You can sign up and sign in. Polar's sandbox then has your customer, its
  email tagged with your stage, as `you+<stage>@example.com`.
- A checkout with Polar's test card completes, and the dashboard shows the
  purchase. Connecting GitHub there invites you to the product's repository.
- Axiom's Development organization shows traces from `browser`, `web`, and
  `argo`, with your stage as `deployment.name`.
- Sentry's `ftll-*-development` projects show errors under your stage's
  environment.

## 7. Day to day

**Checks.** Run `task ci:fix`, then `task ci`, before committing. `task ci`
runs what CI runs: generation, environment, format, lint, types, tests, the
Rust dependency checks, and the API compatibility check. Turborepo caches it;
narrow it with `task ci -- --filter=argo` or `--filter=@ftll/web...`.

**The schema.** `db/schema.sql` is the source of truth. Edit it and restart
`task dev`; your branch changes to match, destructive changes included. Then
write the migration for review and refresh Argo's query cache:

```sh
NAME=add_example task db:diff
task db:prepare
```

`task db:prepare` checks Argo's SQL against a throwaway Postgres built like a
new branch, and rewrites `services/argo/.sqlx`; a changed query doesn't
compile until you run it. Queries name their columns, because a migrated
table keeps its columns in the order migrations added them. Commit the
migration and the cache with the change. Production only ever receives
reviewed migrations.

**The API.** Argo's routes are the contract. After changing one, run
`task generate` to rewrite `services/argo/openapi.json` and the TypeScript
client, and commit both. `task ci` fails on a change that breaks existing
clients; break one only on purpose, with `task ci ALLOW_BREAKING=true`.

**The native app.** With `task dev` running, `task native:ios` or
`task native:android` builds the app's development build, installs it on a
simulator or device, and points it at your stage; it needs Xcode or Android
Studio. Rebuild only when native code changes; otherwise `task native` starts
Metro for the build you have. A phone reaches your stage over Tailscale. See
the [native app](../apps/native/README.md).

**Flags and prices.** Add a flag to `flags/manifest.json`; the next deploy
creates it in PostHog, disabled. Prices and products live in Polar's
dashboard.

**Environment variables.** Follow
[changing a variable](./ENVIRONMENT.md#changing-a-variable). After changing a
stored secret with `task aws:secrets`, restart `task dev`.

## 8. Preview stages

Every pull request gets a stage of its own, `pr-<number>`, deployed when it
opens and on every push, and removed when it closes; the pull request links
its URL. See [pull request previews](./DEPLOYMENTS.md#pull-request-previews).

To put a branch on a public URL without a pull request, deploy a stage to the
Development account:

```sh
task deploy STAGE=<name>
```

It serves `https://<name>.preview.example.com`, needs the domain inputs in
`infra/.env`, and signs in through the Development WorkOS environment's
preview wildcard, so it needs no registration of its own. The name must be a DNS label: up to 63
lowercase letters, digits, and inner hyphens. Remove it with
`task deploy:remove STAGE=<name>`.

## 9. Ship to production

Production deploys only from CI. Get the change onto `main`, then either run
**Deploy Production** from the repository's Actions tab, or push a version
tag:

```sh
git tag v1.2.3
git push origin v1.2.3
```

Pushing to `main` deploys nothing. The workflow runs CI's checks on the commit
first, then deploys Argo, which applies new migrations before it updates, and
then Web. Deploys queue rather than overlap. Afterwards, check
https://example.com and production's Axiom datasets and Sentry projects.

Never deploy production from a laptop. Preparing the Production account and
CI's credentials is a one-time maintainer task in
[CI delivery](./DEPLOYMENTS.md#ci-delivery).
