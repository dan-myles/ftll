# Construct repositories

Register `subject()`, `github_publications_subject()` and `forge_edits_subject()`
in the commander database. Register `github_subject()` separately in
`github.sqlite`. Use FFI permission for SQLite, OpenSSL and worktree. Keep
Rust until the host supplies the authenticated routing and transport below.

| Rust under ftll-commander/src/repos | Blood | Coverage |
| --- | --- | --- |
| mod.rs, carry.rs | carry.blood, refresh.blood, fetch.blood, upstream.blood | Placement, queued clone and cancellation checks, existing checkouts, exact branch and PR tips, candidate refs and blob handoff. |
| mirror.rs | mirror.blood | Bare mirrors, refresh timestamps and backoff, checked effective URLs, atomic fetch, branch and tag bundles, batch exclusions and selected extra refs. |
| publish.rs | actions.blood, publish.blood, upstream.blood, review.blood | Forward scope, link generation, pinned source and target, single-use filesystem claim, ancestry and lease, PR lookup and creation. |
| create.rs | github.blood, upstream.blood | Account selection, project and visibility checks, creation receipt, first push and identity recheck. |
| github.rs, github/cache.rs | github.blood, cache.blood | Account-scoped HTTP interface, conditional REST reads, revision-guarded cache, expiry and storage limits. |
| issues.rs, pulls.rs | graph.blood, pulls.blood, queries.blood | Issue search, pages and thread references, thread PR selector and checks. |
| review.rs, review/actions.rs | review.blood, forge.blood, edits.blood | PR search, page and diff, pinned pagination, GitHub changes and local fallback through the host. |
| edits.rs | edits.blood | Durable claims, replay, changed and uncertain request refusal. Cross-version intent fingerprints need verification. |
| github/batch.rs, github/conditional.rs, github/feeds.rs, github/policy.rs | queries.blood, cache.blood, policy.blood, watch.blood | Direct queries, conditional REST, class caps, quota floors, cooldowns and stale result protection. PullFeed batches up to 32 aliases and compares fingerprints. |

The CLI provides `Routed` from live.blood as `Checkouts` for project and link identity, verified blob
transfer, mirror locking, attachment and forwarding non-GitHub operations.
Use `CachedGitHub` with `AccountHttp` scoped to a single account for an
operation. Supply bounded HTTPS transport there. Keep one `Policy` per scope,
call `admit` before sending, then `observe` and `settle` with the response.
Run `Clone.run` from the queue and clear the pending job on cancellation.
Keep one `FetchState` per mirror under its lock and permit two upstream reads
at a time. Reject redirects and keep tokens out of Git URLs, errors and logs.

Create one `Actions` registry per authenticated satellite generation. At
forward time pass the trusted approved revision and destination, never fields
taken solely from an incoming satellite request. Call `publish` for the
matching step and `finish` on completion. Keep a `Creation` per forwarded
git.publish and discard it on disconnect. Provide credentials only through
the construct. A lost push reply leaves the claim consumed. Review the remote
before issuing a new request. Claims currently remain on disk.

Tests exercise a local Git round trip with ftll.worktree, URL rewriting,
changed approvals, duplicate use, concurrent upstream moves, changed PR heads,
repository replacement, visibility, cache invalidation and offline receipt
replay. GitHub responses were fixtures. Live GitHub verification, satellite
clone cancellation, stale mirror fallback, Autopilot callbacks, and
the full construct forwarding path still need work.


Call open_github(dir) at startup. Keep session() for the listener lifetime and
route repository work to serve(state,config,work,live). Account reads use
the Construct vault’s unscoped github.token and the gateway’s verified TLS.
When the key is absent, session_account asks gh for github.com with prompts
disabled and reuses the result for ten minutes. A local gh fixture checked
the hostname and prompt settings. Background Watch and Autopilot reads use
the watch quota floor. CachedGitHub scopes REST and
GraphQL reads to one credential. Read-only pages can reuse an hour-old
entry on transport failure or rate limits. Fresh checks, mutations, diffs,
permission errors and invalid replies do not use this fallback. The host
keeps a PullFeed per account and repository, passes notification and issue
event pages to observe, then publishes changes returned from refresh. Feed
polling and app delivery still need a host. Autopilot uses fresh reads.

The repos subject handles authenticated fetch, forge, review, issue and pull
uplinks. Each requires a current link generation. Project reads also check
the machine’s checkout and the recorded remote. Issue reads resolve the
thread on that machine. Forwarded create and publish still require a trusted
action from the broker and are not registered as independent uplinks.
A disposable satellite registered on loopback, received the signed-out
forge reply and was refused fetch and pull reads for an unknown project.
