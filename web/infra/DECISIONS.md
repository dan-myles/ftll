# infra decisions

Why this code works as it does, one bullet per decision, each naming the code it covers. The
layout follows Crabstock's `infra/`: one folder per stack with `index.ts` and `stack.ts`, shared
code in `lib/`, hand-written providers in `providers/`, deploy steps in `actions/`.

- `providers/vercel.ts`: Alchemy v2 (the 2.0 betas Crabstock pins) has no Vercel provider; only
  Alchemy 0.x had `alchemy/vercel`. Moving to 0.x would split the house onto two Alchemys, so this
  is a provider of our own in Crabstock's style (its Sentry and PostHog providers), over Vercel's
  REST API, with exactly the two resources the site needs.
- `providers/vercel.ts` (`read`): a project or domain that exists but isn't in this stage's state
  reads as `Unowned`, so Alchemy refuses it (`OwnedBySomeoneElse`) unless `--adopt` is passed.
  Nothing here can take over another Vercel project by sharing its name. `site/site.test.ts`
  proves it against a stand-in API.
- `providers/vercel.ts` (no team id): every call acts on the account that owns `VERCEL_TOKEN`.
  The site belongs on the personal (Hobby) account, and a token for it can't reach a team's.
- `actions/deploy.ts` (`Deploy`): the deploy builds locally with Nitro's `vercel` preset and
  uploads `.vercel/output` with `vercel deploy --prebuilt`, the path Vercel documents for external
  pipelines. Vercel never builds this repository, so it needs no Git connection, and the build
  is the one `task check:web` already runs. The CLI is pinned in the `infra` catalog and gets the
  token through its environment, never its arguments.
- `actions/deploy.ts` (`digest`): the deploy runs again exactly when a file the site's build reads
  changes, tracked or not; a change between plan and apply fails the deploy rather than shipping
  what wasn't planned.
- `release/index.ts`: production deploys only from CI, and the stack owns no resource. The
  project `ftll` is made once by hand and named by its id, so Alchemy never creates, adopts,
  changes or deletes it, and the run's state is in memory. A clean runner has nothing to lose or
  reconcile, which is why no durable state backend (Cloudflare's store, a private repository)
  is needed (the owner, 2026-12-15: production from CI, state safe on clean runners, nothing
  paid). `release/release.test.ts` runs it through Alchemy's CLI on empty state, concurrently,
  and killed midway.
- `.github/workflows/web-deploy.yml` (called by `web-deploy-main.yml`, so GitHub sets
  `job_workflow_ref`, which the policy requires): the job swaps its GitHub OIDC token for a short-lived
  Vercel CLI token (Vercel's documented exchange), under a policy pinned to this repository,
  the `production` environment, main and this workflow, allowing only `deploy` on `ftll` (policy `ftll-production-ci`).
  No Vercel secret is stored. The exchange is inline rather than `vercel/authenticate-cli-action`
  (11 days old when this was written), so the Vercel token is only ever in that step's
  environment; the OIDC request variables are removed for the install and unset right after the
  exchange, and the build gets neither them nor the Vercel token.
- `web-deploy.yml` (checkout of `refs/heads/main`): every run deploys main's tip as of its start,
  because GitHub orders a concurrency group by when runs start waiting, not by commit; the last
  run to execute then ships the newest `web/` (docs/web/DEPLOY.md, "Ordering and liveness"). A
  check that the run's commit is still the tip was rejected: a later commit outside the path
  filter would leave a web change undeployed. The tip and the run's commit are both recorded, in
  the job summary and the deployment's `--meta`.
- `web-deploy.yml` (Commit step, workflow drift): when the tip changed a deploy workflow since the
  run's commit, the run fails instead of building newer source with older steps. A run with the
  newer steps isn't guaranteed to follow (an older run can replace it while it waits, and some
  pushes start no run), so a warning could become a green deploy no one reviewed as a whole;
  Run workflow on main uses the current workflow and is the recovery.
- `web-deploy.yml` (`run_attempt`): Re-run jobs replays an old run, so a re-run fails at once,
  and both concurrency groups give it a name of its own so it can't first replace a pending
  deploy. Run workflow deploys main's tip.
- `web-deploy-main.yml` (group `web-deploy-production-<ref>`): a Run workflow from another branch
  can't replace a pending main run.
- `actions/deploy.ts` (`deploymentUrl`): the URL is the last line of `vercel deploy`'s output that
  is a `*.vercel.app` URL alone, so a notice printed after it can't fail a deploy that has
  already happened.
- `actions/deploy.ts` (`lock`): one deploy per checkout, since the build writes one
  `.vercel/output`; the lock names its process so a killed deploy's lock is taken over. CI
  serializes per stage with its concurrency group.
- `lib/stage.ts`: each preview or personal stage owns its own Vercel project
  (`ftll-<stage>`), so destroying a stage deletes only what it made. They make preview
  deployments, which Standard Protection keeps behind the account's login, so no second public
  copy of the site exists. `site/index.ts` refuses `prod`.
- `lib/state.ts`: preview and personal stages keep local state (`web/infra/.alchemy/`,
  gitignored) on the operator's machine. FTLL has no AWS account
  for Crabstock's S3 store, and Cloudflare's state store would need Workers and Secrets Store
  rights the zone-only token doesn't have. Every resource is found again by name, so lost state
  costs one `--adopt`.
- `domain/index.ts`: the custom domain is its own stack, run by hand, because changing ftll.io is
  a cutover someone approves, not part of every deploy. Cloudflare has no OIDC exchange, and
  Vercel issues and renews the certificate without DNS changes, so Cloudflare is needed only
  for the cutover and its token never goes into CI.
- `domain/index.ts` (guard, `lib/zone.ts` `foreignAddresses`): Cloudflare's DNS record resource
  creates a second A record beside a foreign one rather than replacing it, which would split the
  apex between two hosts. So the stack lists the zone first and stops while ftll.io or
  www.ftll.io has an A, AAAA or CNAME it didn't create. Records of other types and other names
  are never read into a plan.
- `domain/index.ts` (records): the apex gets an A record and www a CNAME, with the values Vercel
  recommends for this project (`/v6/domains/{domain}/config`, rank 1), not proxied, so Vercel
  issues and renews the certificate itself. ftll.io is canonical and www redirects to it with a 308.
- `dns/zone.ts`: the cutover's manual steps act on one record at a time, only an address record
  at the apex or www, and only one present in a saved export, so a typo can't remove anything
  else and every removal can be restored from its file.
