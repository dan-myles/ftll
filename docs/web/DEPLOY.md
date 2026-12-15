# Deploying the site

The landing page (`web/apps/site`, TanStack Start) runs on Vercel, on the personal (Hobby)
account. ftll.io's DNS stays on Cloudflare. Alchemy manages both from `web/infra`, laid out like
Crabstock's `infra/`. Why the code works as it does is in
[web/infra/DECISIONS.md](../../web/infra/DECISIONS.md).

Three stacks:

| Stack | Config | Runs | What it owns |
| --- | --- | --- | --- |
| `ftll-release` | `web/infra/release/index.ts` | CI, on push to main | nothing durable: one production deployment to the pinned `ftll-site` project per run |
| `ftll-site` | `web/infra/site/index.ts` | an operator's machine | one Vercel project per preview or personal stage, and its deployment |
| `ftll-domain` | `web/infra/domain/index.ts` | by hand, once approved | ftll.io and www.ftll.io on `ftll-site`, and their two Cloudflare records |

Production deploys only from GitHub Actions (`.github/workflows/web-deploy.yml`), with a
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

Nothing here is done by an agent or CI. It makes the project, without connecting Git (so
Vercel never deploys on its own), and the OIDC policy that lets the deploy job in. The only
credential is the owner's own `vercel login` session, ended with `vercel logout`.

In a terminal, from any directory:

```sh
bunx vercel@68.0.0 login                        # browser sign-in, Dan's Projects
bunx vercel@68.0.0 project create ftll-site     # a blank project, no Git connection
bunx vercel@68.0.0 project inspect ftll-site    # note its ID, prj_…

bunx vercel@68.0.0 oidc-policies create --name ftll-site-production \
  --issuer https://token.actions.githubusercontent.com \
  --claim aud=https://github.com/dan-myles \
  --claim repository=dan-myles/ftll \
  --claim repository_id=1497249625 \
  --claim sub=repo:dan-myles/ftll:environment:production \
  --claim ref=refs/heads/main \
  --claim job_workflow_ref=dan-myles/ftll/.github/workflows/web-deploy.yml@refs/heads/main \
  --command deploy \
  --project ftll-site                           # prints the policy id, pol_…

bunx vercel@68.0.0 oidc-policies inspect <pol_…> --json   # review the granted scopes
bunx vercel@68.0.0 logout
```

What the policy pins, all at once: this repository, by name and by its immutable id; the
`production` environment (only main may use it); the main branch; and this workflow file on
main. Only `deploy` is allowed, only on `ftll-site`. `inspect` lists the exact scopes `deploy`
implies; expect deployment read and write on that project and nothing team-wide. If they're
broader, delete the policy (`oidc-policies delete`) and don't continue.

The team id (`team_…`) is in Dan's Projects → Settings → General.

Then in GitHub, on dan-myles/ftll:

1. Settings → Environments → New environment → `production`.
2. Deployment branches and tags → Selected branches and tags → Add rule → `main`.
3. Optionally, Required reviewers → yourself, to approve each production deploy.
4. Environment variables (not secrets; neither value is secret):
   `VERCEL_ORG_ID` = the `team_…` id, `VERCEL_PROJECT_ID` = the `prj_…` id.

No secret goes into GitHub. Don't install the Vercel GitHub app ("Add GitHub Scope" in the
dashboard form): the CLI policy doesn't need it, and it would grant Vercel access to the
repository.

**First run, to validate.** Actions → Deploy the site → Run workflow (main). It should end with
the deployment's URL, and `https://ftll-site.vercel.app` should serve the page. If the exchange
fails with `Not authorized.`, a claim didn't match: compare the policy with the job's claims
(the step never prints the token).

## Production deploys

`.github/workflows/web-deploy.yml` runs on every push to main that changes `web/` or the
workflow, and on Run workflow. Pull requests never run it.

- Until `VERCEL_ORG_ID` and `VERCEL_PROJECT_ID` are both set on the `production` environment,
  the job skips every step with a "Deploy skipped" notice instead of failing.
- Permissions: `{}` for the workflow; the job alone gets `contents: read` and `id-token: write`.
- `concurrency: web-deploy-production`, never cancelled midway. A newer push waits and
  replaces any older one still waiting, so production ends on the newest commit.
- Actions are pinned to commit SHAs, and checkout keeps no credentials.
- The token exchange happens inside the deploy step, so the Vercel token lives only in that
  step's processes. Both tokens are masked.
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
| `preview` | `ftll-site-preview` | preview, behind Vercel's login |
| anything else, by default `live_$USER` | `ftll-site-<stage>` | preview, behind Vercel's login |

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
   add domains to `ftll-site` (project-scoped to `ftll-site`). The owner puts them in
   `web/infra/.env` with `CLOUDFLARE_ACCOUNT_ID` and `CLOUDFLARE_ZONE_ID`, runs the steps, then
   revokes both tokens and deletes the file. Nothing stays in CI. Alternatively, steps 6 and 7
   can be done in the dashboards: add the two domains under `ftll-site` → Settings → Domains,
   then create the two records it shows in Cloudflare, DNS only.
1. **Production is live** at `https://ftll-site.vercel.app`, deployed by CI.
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
6. **Apply**: `task domain:deploy`. It adds ftll.io and www.ftll.io to `ftll-site` (www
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
