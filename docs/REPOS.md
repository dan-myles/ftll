# Repos, not folders (G1)

A project is a git repository, named by its remote, that any machine can run a thread on. The
construct keeps one mirror of each repository and is the only machine that talks to the host
(GitHub) for it. Satellites get their copy from the construct over the link, and their pushes go
back the same way. Credentials never leave the construct.

## 0. The ask

> "i guess we dont really want project folders we really want some way to just do git repos so that
> we cn clone them to every machine even if the machine doesnt have them, sort of like that! where
> we can use the constructs git authentication to check this etc, but github ratelimits are a bit
> rough so keep that in mind" (the user, 2026-12-15)

## 1. What others do

**One mirror per repository per host, checkouts borrow from it.** Buildkite's agent keeps one bare
mirror per repository on each host (`git clone --mirror`), shared by every job there, and clones
each job's checkout with `--reference` so objects are not downloaded twice. A file lock serializes
mirror updates, and an update fetches only what the job needs (`git fetch origin <branch>`), which
replaced `git remote update` because refreshing every ref also ran maintenance that broke
checkouts. [Buildkite: git mirrors](https://buildkite.com/docs/agent/v3/git-mirrors)

**Bundles seed a clone from somewhere other than the origin.** Since git 2.38, `bundle-uri` lets a
client download static bundles (a pack plus refs) before fetching the rest from the origin, which
then serves only the small remainder; the bundle refs are sent as `have`s in the follow-up
negotiation, and any bundle failure falls back to a normal fetch. Bundles need no git protocol at
the serving end, so a CDN or a local cache can serve them. [git: bundle-uri](https://git-scm.com/docs/bundle-uri)

**Partial clone needs its remote reachable afterwards.** `--filter=blob:none` fetches commits and
trees but no file contents; checkout fetches the blobs it needs in one batch, and anything else
missing later (`log -p`, `blame`, another commit) is fetched from the promisor remote on demand,
one object at a time. "Use of partial clone requires that the user be online and the origin remote
or other promisor remotes be available for on-demand fetching of missing objects."
[git: partial clone](https://git-scm.com/docs/partial-clone)

**GitHub's limits.**
- REST: 5,000 requests an hour for a user token (15,000 for an Enterprise Cloud org's apps), 60
  unauthenticated per IP. Secondary limits: at most 100 concurrent requests, 900 points a minute
  for REST and 2,000 for GraphQL (a GET costs 1, a write 5), 90 s of CPU per 60 s, and 80
  content-creating requests a minute. On a 403 or 429: wait `retry-after` seconds if present,
  else until `x-ratelimit-reset` when `x-ratelimit-remaining` is 0, else at least a minute, then
  back off exponentially and give up; retrying while limited "may result in the banning of your
  integration". [GitHub: REST rate limits](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api)
- A conditional request (`if-none-match` with a saved `etag`, or `if-modified-since`) that comes
  back `304` "does not count against your primary rate limit", when made with an `Authorization`
  header. Make requests serially rather than concurrently, poll on a fixed schedule only as often
  as needed, and honour `x-poll-interval`. [GitHub: REST best practices](https://docs.github.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api)
- Git over HTTPS or SSH does not draw on the API limits. GitHub throttles it dynamically under
  load and documents one number: at most 15 operations a second per repository. Unauthenticated
  HTTPS clones fall under the tighter unauthenticated limits introduced in 2025.
  [GitHub: repository limits](https://docs.github.com/en/repositories/creating-and-managing-repositories/repository-limits),
  [GitHub changelog: unauthenticated limits](https://github.blog/changelog/2025-05-08-updated-rate-limits-for-unauthenticated-requests/),
  [GitHub community #44515](https://github.com/orgs/community/discussions/44515)

**How other clients name a project.** T3 Code keys a project by its folder (`workspaceRoot`) and
resolves a `repositoryIdentity` from its git remote, a `canonicalKey` of `host/owner/repo`, to
group the same repository across environments and to match pull requests
(`apps/web/src/environmentGrouping.ts`, `apps/server/src/pullRequest/pullRequestSyncKey.ts`). Capy's
projects are GitHub repositories chosen through its GitHub App; each task gets a cloud machine with
them checked out, and the machines hold no GitHub token.
[Capy quickstart](https://docs.capy.ai/quickstart), [Capy GitHub](https://capy.ai/integrations/github)

## 2. Decisions

### 2.1 A repository's name

A repository is named by its remote: `RepoKey` is `host/owner/repo`, lowercased, from any of
`https://host/owner/repo(.git)`, `ssh://git@host/owner/repo.git`, `git@host:owner/repo.git`,
with credentials, ports for the default scheme, a trailing slash and `.git` removed. This is T3
Code's `canonicalKey`, so a project matches across machines, PRs and T3's own grouping. The
remote URL the user gave is kept beside it, since it says whether to use SSH or HTTPS.

**A project is a git repository, and the only way to add one is by its address** (the user,
2026-12-15: "the ONLY way to add a project is a git repo for now, we need it to be a git repo for
advanced features"): the app, `ftll_project add` and any client send `placement.repo_add { url }`;
no surface opens a folder. A repository on a disk is `file:///srv/git/org/app.git`, named
`local/org/app` from its last two folders. A project with a `repo` can run on any machine.

For a background checkout, pass `destination` with an optional `parent` path and `folder` name.
The chosen machine expands `~/` in the parent path. The satellite reserves a new folder there (by default under `~/Developer`) and checks
out a bundle from the Construct. An existing checkout returns its project. `clone.start` uses
the same path. `clone.list` reports progress and `clone.cancel` removes an unfinished checkout.
Later fetches and pushes use the registered project path, including after a restart.

**A folder from before that isn't a repository** shows as "Not a git repo", with one action:
make it a repo (`git.init`, with an optional remote that becomes its `origin`, and with it its
name), or remove it from FTLL. It takes no new thread until it is one; the construct refuses with
what to do. A repository with no remote stays on its own machine.

**Scratch projects are the Construct's.** The chief of staff (unit C1) runs its own thread and its
errands in scratch projects (`sidebar.scratch`), which only the construct makes. They are exempt
from every repo-only rule, never offered to people, and hidden from the repo list, pickers and the
sidebar's repositories.

### 2.2 The construct's mirror

- One bare mirror per repository under `<commander data>/repos/<host>/<owner>/<repo>.git`.
  It fetches branches and tags. On GitHub the same fetch brings in PR heads through
  `+refs/pull/*/head:refs/remotes/origin/pr/*`. Existing mirrors pick up the refspec on
  their next fetch. GitHub's synthetic merge refs stay upstream. Ordinary bundles include
  only branches and tags. Checking out a fork adds the requested PR head to that bundle.
- **Only the construct fetches from the host**, with its own git auth: the user's git config on
  that machine (a credential helper such as `gh auth git-credential` or the OS keychain, or an SSH
  agent). `GIT_TERMINAL_PROMPT=0`, so a missing credential is an error that says what to set up,
  never a prompt.
- **On demand, coalesced.** A fetch runs when a thread starts on the repository, when a satellite
  asks for a newer base, when someone presses Refresh, and on a slow schedule for repositories with
  a thread in the last day (every 30 minutes). An open GitHub PR brings the mirror into
  the minute sweep. The Construct indexes up to 8,192 recent PR numbers per mirror. A
  different head in a newer fetch triggers a fingerprint read regardless of the feed.
  Per repository, one fetch at a time (single flight):
  a request that arrives while one runs waits for it, and a request within the freshness window
  (30 s) after one finished takes its result. Across repositories, at most two fetches at once,
  per GitHub's advice to be serial.
- A failed fetch backs off (1 minute, doubling to 30) and the mirror keeps serving what it has,
  saying how old it is.

### 2.3 Satellites get their copy from the construct, as bundles

A satellite never talks to the host for a repository FTLL manages. Its copy comes from the
construct's mirror as **git bundles over the blob lane**, the way builds (F2) and thread transfer
(H9) already carry code:

1. The satellite says which commits it has (its heads for that repository, none on the first
   clone).
2. The construct makes a bundle of what the satellite lacks (`git bundle create` of the wanted
   refs, `^` each head the satellite has), stores it as a blob, and carries it over.
3. The satellite clones from the bundle the first time, fetches from it after that, and keeps
   per-thread worktrees as today.

Why bundles, not a partial clone or git's protocol over the link: a blobless clone needs its
promisor remote reachable for every missing blob afterwards, so the satellite would need a git
remote helper speaking over the link, fetching blob by blob. Bundles are proven in FTLL already,
leave the satellite a complete repository that works offline, and cost the host nothing: the
bytes go construct to satellite, over the LAN or iroh. A first bundle is the size of the repository;
the blob lane already streams in chunks, and the bundle is capped at the blob store's limit with an
error that says so.

The checkout lives in the satellite's data folder (`repos/<host>/<owner>/<repo>`). Its `origin` is
the upstream URL, so `git remote -v` and tools read true, but fetches and pushes for FTLL go
through the construct. A shell command uses the shell's own Git configuration. Use `ftll_git` for
the construct's authentication. FTLL rejects addresses with embedded HTTP credentials or SSH
passwords. Existing GitHub folders also use the Construct for fetches, pushes, PR checkout and
thread sync. FTLL refuses a GitHub push when the effective destination differs from the
registered origin. Existing GitLab folders keep their local Git and glab settings.

### 2.4 Pushes and pull requests go through the construct

- For a new repository, Publish lists the Construct's GitHub account and organizations.
  The satellite holds the checkout lock and runs approved hooks against a local receiver
  before the Construct creates anything. The Construct takes the name and visibility from
  the pending client request. It records the repository ID, name and visibility for that
  machine and project, then checks them again after receiving the bundle, before pushing.
  The satellite adds `origin` after creation and sets tracking after the push succeeds.
- If the push failed, Publish can resume with the recorded repository. An existing origin
  without a matching record is refused. If GitHub created the repository but the Construct
  lost the response before recording its ID, check GitHub for an empty repository. FTLL
  won't adopt it by name.
- A satellite pushes a thread's branch by bundling the commits the construct's mirror lacks and
  sending them up the link. The construct fetches the bundle into
  `refs/ftll/machines/<machine>/heads/<branch>`, a namespace per machine so two machines never
  overwrite each other. Only the machine running the pending git action can complete it. The
  construct checks that the bundle contains the reviewed commit and that it descends from the
  upstream tip. A lease prevents a concurrent push from being overwritten.
- The satellite runs approved pre-push hooks against a temporary local receiver. It advertises the
  last known upstream tip. The hook sees a local destination. The satellite updates its tracking
  ref only after the construct confirms the push.
- The construct checks GitHub's branch tip and looks up an open pull request before creating
  one. A retry after a lost reply finds the existing pull request. Further pushes update it.
- Credentials, tokens and SSH keys stay on the construct. A satellite holds none.

### 2.5 One GitHub client, on the construct

The repo picker, Publish, GitHub issues, PR reviews and creation, thread sync and Autopilot
share one gateway on the Construct.

- **Reviews.** The project machine asks for the list, page, patch or current head over its
  own link. The Construct checks that the machine holds a copy and resolves the repository.
  It reads up to 3,000 files at one head, shows up to 100 checks with the overall result,
  and loads stack details and the latest 100 line comments. FTLL checks the head after
  reading the patch and again after writing a guide. The Construct handles client edits
  under the same per-issue lock and receipts as issue commands. A merge names the reviewed
  head. Optional branch deletion also names that head, so a later push keeps its branch.
  Forks, the base branch and the default branch are never deletion targets.

- **Issues.** For both existing GitHub folders and managed copies, the Construct resolves
  the repository from the project. It checks search results against that repository, reads
  up to 200 recent comments and serializes edits per issue. It records a request digest
  before a write. A retry returns the recorded outcome. If the Construct stopped before
  recording the outcome, FTLL asks the user to refresh before trying again. The owning
  satellite asks for the issue title and URL when linking a thread. GitLab uses local glab.

- **Eight slots.** REST and GraphQL share the same slots. Each request has 30 seconds, including
  the response body. Identical reads can share a request. Publication checks and mutations always
  make their own requests.
- **Conditional reads.** The Construct keeps validators and the latest successful responses in
  `github.sqlite` under its private data directory. It keeps up to 512 bodies or 16 MiB for one
  hour. A 304 renews the entry. The key includes the host and a credential fingerprint. A mutation
  advances the cache revision so a late read cannot put the old snapshot back.
- **GraphQL batches.** Compatible reads share a document across repositories. A batch
  takes up to 25 PRs in 10 ms. Branch discovery takes up to 50 heads in 50 ms on demand or
  25 in 500 ms in the background. Each alias gets its own result and errors. Credentials,
  cache revisions and traffic classes never share a batch.
- **Change feeds.** Linked PRs and Autopilot share one conditional events request per
  public repository. Private repositories first share the account's notifications feed
  with `If-Modified-Since`. If the token lacks access, the Construct tries repository
  events. It honors `X-Poll-Interval`, including after a restart. Both feeds are hints.
  A full page or an unavailable feed triggers a fingerprint check. Otherwise the Construct
  checks PRs named by a new event, PRs whose git heads moved and PRs with CI in progress.
- **Polling.** Check a PR every minute while CI runs or for 30 minutes after an update,
  then every five minutes. Try a missing PR or branch again in 15 minutes. Stop at merge
  or a day after closure. Failed reads back off from one minute to 15. A user refresh
  bypasses those timers.
- **Changes since the last read.** A full observation includes the head and base, check
  counts, review and comment activity, and merge state. Later sweeps compare those fields
  before fetching details. A full read every 30 minutes catches edits outside the summary.
  Branch discovery gets only matching numbers and branch names before reading a match.
  Only the interactive inspection asks for diff statistics.
- **Conditional checks.** When GraphQL has less headroom than REST, linked PRs can
  revalidate the PR, check runs, combined status and workflow runs. Reuse requires a 304 on
  every page, the same head and matching page contents. It lasts at most five minutes.
  Autopilot always rechecks the complete evidence before acting. Manual refresh skips the
  saved result.
- **Quota.** GitHub reports the limit, balance and reset time for each resource. An older response
  cannot restore spent quota or cancel a newer pause. A background read takes twice as long to
  come due at 25–50% remaining and four times as long below 25%.
- **Traffic limits.** Each resource has rolling hourly caps. A conditional request counts here
  even when GitHub charges nothing.

  | Work | Requests per hour | Stops at |
  | --- | ---: | ---: |
  | User request | 5,000 | 0% |
  | Autopilot action | 2,000 | 10% |
  | Watch | 1,500 | 12% |
  | Background sync | 750 | 15% |
  | Prefetch | 250 | 25% |

- **Backoff.** FTLL honors `Retry-After` in seconds or as an HTTP date. Otherwise it uses a future
  reset time or waits 30 seconds, doubling to 15 minutes. Background work staggers its return
  over five seconds. A manual refresh can use the reserve. A 429 or an explicit retry time makes
  everyone on that account wait.
- **No tight polling.** An active or watched thread checks its open PR once a minute. Idle
  threads check every ten minutes. Sync stops when the PR closes.
- **Budget on show.** Settings, Source control shows how many requests the construct has left
  across all machines and when the budget resets. A separate wait can apply while requests remain
  if GitHub asks FTLL to slow down.
- **Token.** FTLL's own secret `github.token` (Settings, Secrets) if set, else `gh auth token` on
  the construct, else unauthenticated (60 an hour, and Settings says so).

### 2.6 The model and migration

- `Project` gains `repo: Option<RepoKey>` and `remote: Option<String>`. Its `checkouts` stay: a
  checkout is now a machine's copy of the repository, made by FTLL or found on migration.
- A thread names its repository (through its project), a base ref and its branch, as today.
- **Migration**, once per satellite as it first runs with repos (a `meta` key marks it done): each
  non-scratch project from before is looked at. A repository records `git`, its `origin` and its
  name; a folder that isn't one is marked `git: false`. Projects added later are looked at as they
  are added, and a folder added through the old wire command is left unmarked. Folder projects on
  several machines with the same name stay separate projects for now; merging them is a follow-up.

### 2.7 Placement

A thread on a repository project can go to any machine that runs threads (F1's roles). A machine
that already has a checkout goes first (it is warm), then the least busy; one without a checkout
gets a clone from the construct before the thread starts, and the thread says "Cloning on forge".

### 2.8 UI

- **Add a repo:** paste a URL, or pick from the construct's GitHub repositories (cached, conditional
  requests).
- The sidebar groups threads by repository.
- Each machine's tile lists the repositories it has, with clone progress the first time.
- Built from `ftll-design` parts, snaps in dark and light; A1 adds motion after it lands.

### 2.9 Protocol

One protocol change for the model and the satellite steps, at main's number plus one when it lands.

## 3. Verification

- No test talks to GitHub. A local bare repository stands in for the upstream (counting fetches
  with a `reference-transaction` or `pre-receive` hook and the server's log), and a fake GitHub API
  server serves REST and GraphQL with `etag`, 304 and a 429 with `retry-after`.
- **The e2e:** a throwaway construct and two satellites. Add a repository; a thread on a satellite
  that lacks it clones from the construct, and the upstream sees one fetch; a second thread on the
  other satellite within the freshness window adds none; the agent commits and pushes, the branch
  lands upstream through the construct, and no satellite holds a credential.
- **Rate limit:** the fake API answers 429 with `retry-after`; FTLL waits that long, Settings says
  so, and no request is retried in a loop.

## 4. Plan

1. This document; the construct's mirror with coalesced fetches; the GitHub client with conditional
   requests and backoff. **Built:** `ftll_protocol::repos::RepoKey`, `ftll-commander/src/repos/`
   (`mirror.rs`, `github.rs`), the `github.token` secret read through K2's store; tests
   `repos::a_burst_of_asks_is_one_fetch_from_the_host_and_a_refresh_one_more` (six asks, one
   upstream fetch counted by its `upload-pack`) and
   `repos::the_github_client_asks_conditionally_and_waits_out_a_limit_without_asking`.
2. Satellite clone and fetch from the construct; pushes through the construct. **Built:** the
   construct's steps `repos.heads`, `repos.receive` and `repos.send` (protocol 106),
   `ftll-commander/src/repos/carry.rs` (`ensure`, `push`), `ftll-satellite/src/repos.rs` (copies
   under `<data>/repos/`). The mirror is a bare clone, so its HEAD names the upstream's default
   branch, which a new copy checks out. Test
   `repos::satellites_clone_from_the_mirror_and_push_through_the_commander`: two satellites over
   real links, one upstream fetch for both copies, and a branch pushed twice (the second leased on
   the first) lands upstream.
3. The repository model, migration and protocol (3a); the UI (3b). **3a built:** `Project.git`,
   `remote` and `repo`; `placement.repo_add`; `git.init` with a remote; the one-time look
   (`ftll_satellite::repos::migrate`); placement refusing a folder that isn't a repository and
   cloning a repository onto the machine a thread goes to (`ftll_commander::repos::copy_for_thread`);
   `ftll_project add` takes a `url`, and its `scratch` and `promote` are gone (the Construct's alone).
   Test `repos::a_repo_is_added_by_its_address_and_cloned_wherever_its_threads_go`.
   **3b, Add a repo.** Open the sheet with the sidebar's +, Home, Swarms or ⌘K. Paste a URL,
   type `owner/name` or pick a GitHub repository. The construct lists the 100 most recently pushed
   repositories through its shared client (`placement.github_repos`, protocol 111). Typing filters
   the list locally. When GitHub limits API requests, the sheet shows the retry time and still
   accepts an address. Setup takes an address for the first project. Both paths send
   `placement.repo_add`. The app no longer offers the folder chooser, New scratch thread or Turn
   into project.
   **3b, placement and status.** The new-thread picker and the empty thread’s machine menu say
   which machines need a clone. Machines lists each checkout and shows the first copy being
   prepared on a chosen machine until the shell reports it or the request ends. A migrated folder
   offers Make it a repo, with an optional origin. Settings, Source control and
   `ftll_project github_budget` read the construct’s last rate limit and retry time through
   `placement.github_budget` (protocol 116). Opening Settings sends nothing to GitHub.
4. Managed git actions and the end-to-end test. The satellite asks over its existing link
   (`repos.create`, `repos.publish`, `repos.fetch`, `repos.forge`, `repos.pull_read`). The construct resolves the
   project and upstream. Manual and automatic pulls, PR worktrees and transfer recovery get
   objects from its mirror. Warm launches refresh existing mirrors in the background. The
   construct also refreshes mirrors with thread activity in the last day every 30 minutes.
   `repos::a_repo_is_added_by_its_address_and_cloned_wherever_its_threads_go` races two adds,
   counts one upstream fetch for two threads, approves a hook, retries a push, rejects another
   machine's divergent push and pulls an upstream change with direct satellite transport disabled.
   `up::git::publish_from_a_new_checkout` runs the two-machine case with OpenCode and `ftll_git`.
