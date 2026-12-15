# Deploying the site

The landing page (`web/apps/site`, TanStack Start) runs on Vercel, on the personal (Hobby)
account. ftll.io's DNS stays on Cloudflare. Alchemy manages both from `web/infra`, laid out like
Crabstock's `infra/`. Why the code works as it does is in
[web/infra/DECISIONS.md](../../web/infra/DECISIONS.md).

Two stacks, deployed separately:

| Stack | Config | What it owns |
| --- | --- | --- |
| `ftll-site` | `web/infra/site/index.ts` | one Vercel project per stage, and its deployment |
| `ftll-domain` | `web/infra/domain/index.ts` | ftll.io and www.ftll.io on the production project, and their two Cloudflare records |

Deploying the site never touches DNS. Changing where ftll.io points is the cutover, a separate
step someone approves.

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
  others. FTLL uses local state (see State).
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
- **Deployment protection**: Standard Protection, the default, keeps preview deployments behind
  the account's login and leaves production domains public, including the production
  `.vercel.app` one ([deployment protection](https://vercel.com/docs/deployment-protection)).

## Prerequisites

Accounts, all on free plans:

- **Vercel**, the personal (Hobby) account.
- **Cloudflare**, the account that holds the ftll.io zone (registrar and DNS).

Tools: Bun (the pin in `web/package.json`) and Task. `task install` installs the rest, the
Alchemy and Vercel CLIs included.

Tokens, in `web/infra/.env` (copy `web/infra/.env.example`; the file is gitignored), or exported
in your shell:

| Variable | Where | Scope |
| --- | --- | --- |
| `VERCEL_TOKEN` | vercel.com → Account settings → Tokens | the personal account (not a team), with an expiry |
| `CLOUDFLARE_API_TOKEN` | dash.cloudflare.com → My profile → API tokens → Create custom token | Zone · Zone · Read and Zone · DNS · Edit; Zone resources: Include · Specific zone · ftll.io |
| `CLOUDFLARE_ACCOUNT_ID` | the zone's Overview page | not secret |
| `CLOUDFLARE_ZONE_ID` | the zone's Overview page | not secret |

Only the domain stack and the `dns:*` commands need the Cloudflare values. Nothing prints a
token: requests carry them in headers, the Vercel CLI gets its token from the environment, and
error messages leave them out.

## Stages

| Stage | Vercel project | Deployment | Who can see it |
| --- | --- | --- | --- |
| `prod` | `ftll-site` | production | everyone: `https://ftll-site.vercel.app`, then ftll.io |
| `preview` | `ftll-site-preview` | preview | the account, behind Vercel's login |
| anything else, by default `live_$USER` | `ftll-site-<stage>` | preview | the account, behind Vercel's login |

Each stage owns its project, so destroying a stage removes only what it made. The production
project is protected: no plan may delete or replace it. Only `prod` can deploy the domain stack.

## Commands

From the repository root:

```sh
task plan:site                 # what a deploy to your personal stage would change
task deploy:site               # build and deploy to your personal stage
task deploy:site STAGE=preview
task destroy:site              # remove your personal stage's project
task plan:site STAGE=prod
task deploy:prod               # build and deploy production; never touches DNS

task dns:export                # save the whole ftll.io zone to ~/.ftll-coord/dns/ (read-only)
task domain:plan               # show the cutover
task domain:deploy             # apply it, once approved
```

The same scripts exist in `web/infra/package.json` (`bun run deploy:prod`, `dns:release`,
`dns:restore`, `domain:destroy` and the rest). Pass Alchemy flags after `--`, for example
`task deploy:prod -- --yes`.

A deploy builds the site with `NITRO_PRESET=vercel`, uploads `.vercel/output`, and prints the
deployment's URL. It runs again only when a file the build reads changes; `-- --force` runs it
anyway.

## Cutover

This moves ftll.io from wherever it points now to Vercel. Only the apex and www address records
change; nothing else in the zone is read into a plan or written.

If ftll.io's nameservers aren't Cloudflare's yet: add the zone in Cloudflare (free plan), let it
import the existing records, check them against the old provider's, then change the nameservers
at the registrar and wait until `dig NS ftll.io +short` shows Cloudflare's. Only then continue.
(As of 2026-12-15, ftll.io is registered at Cloudflare and already uses its nameservers.)

1. **Deploy production** and check it at `https://ftll-site.vercel.app`: `task deploy:prod`.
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
  Deployments → … → Promote), or `vercel rollback` with the CLI. Then fix forward and redeploy.
- **The cutover**: `bun run --cwd web/infra domain:destroy` removes the two records and the two
  Vercel domains it created, and nothing else. Then
  `bun run --cwd web/infra dns:restore ~/.ftll-coord/dns/<export>.json <record id>` puts back
  each record you released, from the export. It refuses while the name still has address records.
- **A personal or preview stage**: `task destroy:site STAGE=<stage>`.

## State

Alchemy's state is local: `web/infra/.alchemy/state/<stack>/<stage>/`, gitignored, on the
machine that deploys. It holds ids and outputs, never a token. Deploy production from one
machine. If the state is lost, the next deploy finds `ftll-site` and the domain records by name
and stops with `OwnedBySomeoneElse`; run it once with `-- --adopt` to take them back. Moving to
Cloudflare's state store later means giving the token Workers and Secrets Store rights, and
`lib/state.ts` changes to `Cloudflare.state()`.
