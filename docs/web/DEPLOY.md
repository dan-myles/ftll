# Deploying the site

The landing page (`web/apps/site`, TanStack Start) runs on Vercel, on the personal (Hobby)
account. ftll.io's DNS stays on Cloudflare. Alchemy manages both from `web/infra`, laid out like
Crabstock's `infra/`. Why the code works as it does is in
[web/infra/DECISIONS.md](../../web/infra/DECISIONS.md).

Three stacks:

| Stack | Config | Runs | What it owns |
| --- | --- | --- | --- |
| `ftll-release` | `web/infra/release/index.ts` | CI, on push to main and by hand | nothing durable: one production deployment to the pinned `ftll` project per run |
| `ftll-site` | `web/infra/site/index.ts` | an operator's machine | one Vercel project per preview or personal stage, and its deployment |
| `ftll-domain` | `web/infra/domain/index.ts` | by hand, once approved | ftll.io and www.ftll.io on `ftll`, and their two Cloudflare records |

Production deploys only from GitHub Actions (`.github/workflows/web-deploy-main.yml`, which
calls `web-deploy.yml`), with a
short-lived token from Vercel's OIDC exchange and no stored secret. Deploying never touches DNS.
Changing where ftll.io points is the cutover, a separate step someone approves.

## What was verified, and where

Checked on 2026-12-15 against the packages and docs below, not from memory.

- **Alchemy has no Vercel provider in v2.** npm has no `@alchemy.run/vercel`, and `alchemy`
  2.0.0-beta.87/88 exports none. Only Alchemy 0.x had `alchemy/vercel`. So `web/infra` keeps
  Crabstock's v2 setup and adds its own provider (`providers/vercel.ts`), the way Crabstock adds
  Sentry and PostHog. Sources: the published packages `alchemy@2.0.0-beta.87` and
  `@alchemy.run/cloudflare@2.0.0-beta.87`.
- **Alchemy's Cloudflare DNS record** (`Cloudflare.DNS.Record`, `src/DNS/Record.ts` in
  `@alchemy.run/cloudflare`): with no state, it treats a record of the same name, type and
  content as `Unowned` and won't take it over without `--adopt`. A record with *different*
  content is left alone and a new one is created beside it. That second rule is why the domain
  stack checks the zone first (see Cutover).
- **Alchemy's credentials**: environment variables win over any `alchemy login` profile. For
  Cloudflare that's `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`
  (`src/Auth/AuthProvider.ts`, `readEnvironment`). Stacks read `web/infra/.env` through
  `Secrets.DotEnv()`.
- **Alchemy's state**: v2 offers local files (`localState`), Cloudflare's Worker-backed store and
  others. Production needs none, and the other stages use local files (see State and concurrency).
- **TanStack Start on Vercel**: both
  [TanStack's hosting guide](https://tanstack.com/start/latest/docs/framework/react/guide/hosting)
  and [Vercel's TanStack Start guide](https://vercel.com/docs/frameworks/full-stack/tanstack-start)
  deploy through the `nitro/vite` plugin. With the `vercel` preset it writes
  [Build Output API](https://vercel.com/docs/build-output-api) files to `.vercel/output`. Static
  files are served from `static/`, hashed assets get `max-age=31536000, immutable`, and every
  other request goes to one Node.js function (`__server.func`, `nodejs26.x`, response streaming
  on). Node.js 26 is Vercel's current default
  ([Node.js versions](https://vercel.com/docs/functions/runtimes/node-js/node-js-versions)).
- **Deploying a prebuilt build**: `vercel deploy --prebuilt` with `VERCEL_TOKEN`,
  `VERCEL_ORG_ID` and `VERCEL_PROJECT_ID` set
  ([external pipelines](https://vercel.com/docs/git/external-pipelines),
  [deploying from the CLI](https://vercel.com/docs/cli/deploying-from-cli)).
- **Vercel's REST API** ([openapi.vercel.sh](https://openapi.vercel.sh/)): projects
  (`/v9/projects/{idOrName}`, `POST /v11/projects`), project domains
  (`POST /v10/projects/{idOrName}/domains`, with `redirect` and `redirectStatusCode`), and
  `GET /v6/domains/{domain}/config?projectIdOrName=`, whose `recommendedIPv4` and
  `recommendedCNAME` (rank 1) are this project's own records. Vercel refuses a domain on a
  project whose latest production deployment failed, so the site deploys first.
- **Vercel's records for an outside DNS provider**
  ([custom domains](https://vercel.com/docs/domains/set-up-custom-domain),
  [apex troubleshooting](https://vercel.com/docs/domains/troubleshooting)): an A record at the
  apex with the project's recommended IP (often `76.76.21.21`, newer projects get others such as
  `216.198.79.1`, so it's read from the API, never hard-coded), and a CNAME for www to the
  project's recommended target. Remove any other apex A or AAAA first. Not proxied, so Vercel
  can issue the certificate.
- **OIDC from GitHub Actions to Vercel**
  ([Vercel CLI with OIDC](https://vercel.com/docs/cli/oidc),
  [OIDC policies](https://vercel.com/docs/oidc/policies),
  [`vercel oidc-policies`](https://vercel.com/docs/cli/oidc-policies)): a "Vercel CLI" policy on
  the team trusts tokens from `https://token.actions.githubusercontent.com` whose claims match
  exactly (every claim name must match; repeating a name allows more values). The job posts its
  GitHub token to `https://api.vercel.com/login/oauth/token` with the Vercel CLI client id
  `cl_HYyOPBNtFMfHhaUn9L4QPfTZz6TP47bp` and the team id, and gets a short-lived access token.
  The token carries the permission scopes the allowed commands need, only on the policy's
  projects. Vercel documents no plan limit, and the Hobby team's Settings → Build and
  Deployment shows OIDC Policies. The policy can be created from the CLI with raw claims, so it
  doesn't need the Vercel GitHub app.
- **Token scopes** ([access tokens](https://vercel.com/docs/accounts/access-tokens)): a
  project-scoped token is refused for user- or team-level resources and other projects, and
  creating a project is team-level. So the project is made once, by hand (see Bootstrap), and
  CI never creates one.
- **Cloudflare** has no OIDC exchange for its API; CI would need a stored API token. It's only
  needed for the cutover, so it stays out of CI.
- **Deployment protection**: Standard Protection, the default, keeps preview deployments behind
  the account's login and leaves production domains public, including the production
  `.vercel.app` one ([deployment protection](https://vercel.com/docs/deployment-protection)).

## Bootstrap (once, by the owner)

One-time setup in the browser, outside CI, done on 2026-12-15 with the owner's approval of the
policy. Repeat it to rebuild the setup from nothing:

1. **The project.** Vercel → Dan's Projects → a blank project named `ftll`, with no Git
   connection, so Vercel never builds or deploys on its own. Vercel assigned it the production
   domain `https://project-2fo6b.vercel.app`, which serves nothing (`DEPLOYMENT_NOT_FOUND`)
   until the first CI deploy succeeds. Don't connect Git
   or install the Vercel GitHub app ("Add GitHub Scope"): CI is the only deploy path, and the
   policy below binds by claims without the app.
2. **The OIDC policy `ftll-production-ci`.** Dan's Projects → Settings → Build and Deployment →
   OIDC Policies → Add Vercel CLI Policy:

   | Field | Value |
   | --- | --- |
   | Issuer | `https://token.actions.githubusercontent.com` |
   | `aud` | `https://github.com/dan-myles` |
   | `repository` | `dan-myles/ftll` |
   | `repository_id` | `1497249625` (immutable; survives a rename) |
   | `sub` | `repo:dan-myles/ftll:environment:production` |
   | `ref` | `refs/heads/main` |
   | `job_workflow_ref` | `dan-myles/ftll/.github/workflows/web-deploy.yml@refs/heads/main` |
   | Commands | `deploy` only |
   | Projects | `ftll` only |

   Every claim must match, so only this workflow file, on main, in the `production`
   environment, can get a token, and the token can only deploy to `ftll`. The form's "Scopes
   enabled" list shows exactly what `deploy` implies; it should be deployment access on `ftll`
   and nothing team-wide.
3. **GitHub.** dan-myles/ftll → Settings → Environments → `production`, limited to the `main`
   branch, with two environment variables (neither is secret): `VERCEL_ORG_ID` (the team id,
   `team_…`, from Dan's Projects → Settings → General) and `VERCEL_PROJECT_ID` (`ftll`'s id,
   `prj_…`, from its Settings → General). Optionally, a required reviewer approves each deploy.

No secret is stored anywhere for production deploys. The same policy can be made from the CLI:
`vercel oidc-policies create` with one `--claim` per row, `--command deploy` and
`--project ftll`; `vercel oidc-policies inspect <pol_…> --json` lists its scopes.

## First deploy: validation

The merge that lands the two workflows changes `web/**` and both workflow files, so it starts
the first run. Check, in order:

1. Actions → Deploy the site: the run is on main, in the `production` environment.
2. The Deploy step passes the exchange. A failure there prints only "Vercel issued no token" and
   means a claim didn't match the policy; nothing was deployed.
3. The log shows `[Vercel.Deploy]` succeeding and a `https://…vercel.app` deployment URL. No
   token appears: both are masked, and the step never prints them.
4. `https://project-2fo6b.vercel.app/` and the deployment URL serve the server-rendered page over
   HTTPS (`<title>FTLL: something is coming</title>` in `curl -s` output), `/og.png` returns an
   image, and an unknown path returns 404.
5. Lighthouse (mobile) on the production URL.

To roll back: the project's Deployments → the previous good deployment → Instant Rollback (or
Promote). The first deployment has no predecessor; if it's bad, fix forward, or remove it from
the Deployments list so the domain shows nothing again.

## Production deploys

Two workflows:

- `.github/workflows/web-deploy-main.yml` holds the triggers: every push to main that changes
  `web/` or either workflow file, and Run workflow (on main). Pull requests never run it. Its
  only job calls `web-deploy.yml`, with `contents: read` and `id-token: write` and no secrets.
  Its runs share the concurrency group `web-deploy-production`.
- `.github/workflows/web-deploy.yml` is the deploy job, a reusable workflow (`workflow_call`).
  It runs in the `production` environment, checks the repository and `refs/heads/main` itself,
  and has the same two permissions, which a called workflow can only keep or lower. The job has
  its own concurrency group, `web-deploy-production-job`, so deploys are serialized even when
  another workflow calls it.

**Serialization.** Both groups use `cancel-in-progress: false`. GitHub keeps at most one
running and one pending run per group: a newer pending run replaces an older pending one, and
a running deploy is never cancelled. So during a deploy, of several pushes only the newest
waits, and production ends on the newest commit. The names differ on purpose: a run that holds
the caller's group and then waits for the same name on the job would wait on itself. Not
validated before merge: the grouping is GitHub's runtime behaviour, checked here only by
reading the files; on one machine, the deploy lock in `actions/deploy.ts` is tested.

Why two: GitHub sets the OIDC claim `job_workflow_ref` only for a job in a called workflow.
For this job it names the called file at the caller's ref,
`dan-myles/ftll/.github/workflows/web-deploy.yml@refs/heads/main`, which the policy requires.
The other claims describe the caller's run: `ref` is `refs/heads/main`, `repository` and
`repository_id` this repository, and `sub` is `repo:dan-myles/ftll:environment:production`
from the called job's environment. The job requests the token with no audience, so `aud` is
GitHub's default, `https://github.com/dan-myles`.

**The boundary.** The policy pins the called file, not its caller: any workflow on main in
this repository could call `web-deploy.yml` and get a deploy token. What bounds that is the
called job's own guard (this repository, main), the `production` environment (main only), its
two permissions, and review of what lands on main. Workflows in other repositories can't:
`repository` and `repository_id` name the caller's repository.

- If `VERCEL_ORG_ID` or `VERCEL_PROJECT_ID` is missing from the `production` environment, the
  job fails at its first step ("Deploy not configured"), so a green run always means a
  deployment.
- Actions are pinned to commit SHAs, and checkout keeps no credentials.
- The token exchange happens inside the deploy step, so the Vercel token lives only in that
  step's processes. Both tokens are masked and never printed.
- The release stack (`release/index.ts`) builds the site and runs `vercel deploy --prebuilt
  --prod` with `VERCEL_ORG_ID` and `VERCEL_PROJECT_ID`. It makes no other Vercel call.

## State and concurrency

- **Production keeps no state.** The release stack owns no resource: the project is named by
  id, never created, adopted, changed or deleted by Alchemy. Its state is in memory and gone
  when the run ends. A clean runner, a lost state file or a second machine can't leave state
  that disagrees with Vercel, because there is none to disagree. A paid or extra state backend
  isn't needed.
- **Each run is one new deployment.** Vercel points production at the last `--prod` deployment
  that finishes. A run cancelled or killed midway leaves an unfinished deployment that never
  becomes production; the next run makes a new one.
- **One deploy at a time.** In CI, the concurrency group. On one machine, the deploy also takes
  `web/apps/site/.vercel/deploy.lock`, naming its process: a second deploy stops with "Another
  deploy (process N) is running", and a lock left by a killed deploy is taken over.
- **Tested** (`web/infra/release/release.test.ts`, Alchemy's real CLI and the site's real build,
  with a stand-in Vercel CLI and API): two clean runs each deploy once to the pinned ids and
  make no project API call and no state file; a run during a deploy stops; a run killed
  mid-deploy doesn't block the next, which deploys; a project name or a missing team id
  deploys nothing. `site/site.test.ts` checks that a preview or personal stage never takes
  over an existing project of the same name.
- **Preview and personal stages** keep Alchemy's local state (`web/infra/.alchemy/`, gitignored)
  on the operator's machine. Lost state there stops at `OwnedBySomeoneElse`; `-- --adopt`
  takes the stage's own project back.

## Preview and personal stages

Need a token for the operator's own account in `web/infra/.env` (template:
`web/infra/.env.example`) or the shell. They aren't run by CI.

| Stage | Vercel project | Deployment |
| --- | --- | --- |
| `preview` | `ftll-preview` | preview, behind Vercel's login |
| anything else, by default `live_$USER` | `ftll-<stage>` | preview, behind Vercel's login |

```sh
task plan:site                 # what a deploy to your personal stage would change
task deploy:site               # build and deploy to it
task deploy:site STAGE=preview
task destroy:site              # remove your personal stage's project
```

`prod` is refused here; production deploys only from CI.

## Cutover

This moves ftll.io from wherever it points now to Vercel. Only the apex and www address records
change; nothing else in the zone is read into a plan or written.

If ftll.io's nameservers aren't Cloudflare's yet: add the zone in Cloudflare (free plan), let it
import the existing records, check them against the old provider's, then change the nameservers
at the registrar and wait until `dig NS ftll.io +short` shows Cloudflare's. Only then continue.
(As of 2026-12-15, ftll.io is registered at Cloudflare and already uses its nameservers.)

0. **Credentials, for this step only.** A Cloudflare API token (custom: Zone · Zone · Read and
   Zone · DNS · Edit, on the ftll.io zone only, with a short expiry), and a Vercel token that can
   add domains to `ftll` (project-scoped to `ftll`). The owner puts them in
   `web/infra/.env` with `CLOUDFLARE_ACCOUNT_ID` and `CLOUDFLARE_ZONE_ID`, runs the steps, then
   revokes both tokens and deletes the file. Nothing stays in CI. Alternatively, steps 6 and 7
   can be done in the dashboards: add the two domains under `ftll` → Settings → Domains,
   then create the two records it shows in Cloudflare, DNS only.
1. **Production is deployed** by CI, and `https://project-2fo6b.vercel.app/` serves the page
   (see First deploy: validation).
2. **Export the zone**: `task dns:export`. Keep the file; it's the rollback. Note the ids of any
   A, AAAA or CNAME records at ftll.io and www.ftll.io.
3. **Lower their TTL** a day ahead if it's long (the dashboard, or leave it: proxied and "Auto"
   records are already 300 seconds).
4. **Plan**: `task domain:plan`. While an old address record exists, it stops and lists it. That's
   expected.
5. **Release the old records**, one at a time:
   `bun run --cwd web/infra dns:release ~/.ftll-coord/dns/<export>.json <record id>`. It deletes
   only an apex or www address record that's in the export and unchanged since. From here, the
   domain doesn't resolve until step 6 finishes, so run 5 and 6 back to back.
6. **Apply**: `task domain:deploy`. It adds ftll.io and www.ftll.io to `ftll` (www
   redirecting to the apex with a 308), then creates the A and CNAME records Vercel recommends,
   DNS only.
7. **Verification**: if the deploy's output shows `verified: false` with a TXT challenge, Vercel
   wants proof of ownership (this happens when the domain was used on another Vercel account).
   Add that one TXT record at `_vercel.ftll.io` in the dashboard and run `task domain:deploy`
   again.
8. **Check**:

   ```sh
   dig +short A ftll.io                 # the A value the deploy used
   dig +short CNAME www.ftll.io         # the project's vercel-dns target
   curl -sI https://ftll.io | head -1   # HTTP/2 200
   curl -sI https://www.ftll.io | grep -iE '^(HTTP|location)'   # 308 to https://ftll.io/
   curl -s https://ftll.io | grep -o '<title>[^<]*'
   curl -sI https://ftll.io/og.png | head -1
   echo | openssl s_client -connect ftll.io:443 -servername ftll.io 2>/dev/null \
     | openssl x509 -noout -issuer -dates   # Vercel issues it within minutes
   ```

### What DNS can't do

Pointing ftll.io at Vercel stops the domain serving the old site. It does **not** stop or delete
the old hosting. If that is a CloudFront distribution in another AWS account, it keeps running
(and billing) until it's disabled and deleted in that account, and its `*.cloudfront.net` URL
keeps serving the old content until then. Its certificate for ftll.io stays valid until it
expires. Closing it is outside this repository.

## Rollback

- **A bad site deploy**: promote the previous production deployment in Vercel (the project's
  Deployments → … → Promote). Then fix forward; the next push to main deploys.
- **The cutover**: `bun run --cwd web/infra domain:destroy` removes the two records and the two
  Vercel domains it created, and nothing else. Then
  `bun run --cwd web/infra dns:restore ~/.ftll-coord/dns/<export>.json <record id>` puts back
  each record you released, from the export. It refuses while the name still has address records.
- **A personal or preview stage**: `task destroy:site STAGE=<stage>`.
