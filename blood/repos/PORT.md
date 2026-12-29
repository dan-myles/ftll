# Construct repositories

Register `subject()`, `github_publications_subject()` and `forge_edits_subject()`
in the commander database. Register `github_subject()` separately in
`github.sqlite`. Use FFI permission for SQLite, OpenSSL and worktree. The CLI supplies
authenticated routing and transport.

| Rust under ftll-commander/src/repos | Blood | Coverage |
| --- | --- | --- |
| mod.rs, carry.rs | carry.blood, refresh.blood, fetch.blood, upstream.blood | Placement, queued clone and cancellation checks, existing checkouts, exact branch and PR tips, candidate refs and blob handoff. |
| mirror.rs | mirror.blood | Bare mirrors, refresh timestamps and backoff, checked effective URLs, atomic fetch, branch and tag bundles, batch exclusions and selected extra refs. |
| publish.rs | forward.blood, actions.blood, publish.blood, upstream.blood, review.blood | Forward scope, link generation, pinned source and target, single-use SQLite claim, ancestry and lease, PR lookup and creation. |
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

The server pins each outgoing git.action or git.publish to the selected
satellite generation. Only one matching step can be in flight per request.
The satellite validates the checkout and pre-push hooks. A reviewed push
also carries the preview digest. The Construct recomputes it from the source,
received commit, destination, tip, base and registered URL before pushing.
For actions which create a commit, the commit ID first becomes available
on the authenticated satellite. The Construct checks it against the received
bundle. A PR uses the forwarded text and must match the published revision.
A lost push reply leaves the claim consumed. Review the remote before
issuing a new request. The request IDs have no expiry. A unique digest index in each
mirror keeps replay protection. Maintenance and publication both compact
legacy claim files after the database commits.

Tests exercise a local Git round trip with ftll.worktree, URL rewriting,
changed approvals, duplicate use, concurrent upstream moves, changed PR heads,
repository replacement, visibility, cache invalidation and offline receipt
replay. GitHub responses were fixtures. The assembled CLI and satellite pushed a reviewed commit through the
Construct. A local Git wrapper permitted only file transport, mapped a
GitHub-shaped URL to a disposable bare repository and refused pushes outside
the Construct. The tip matched the preview and exactly one claim remained.
The satellite owner repeated the same check with a direct file origin.
A checkout can reuse objects from the last atomic fetch after verifying the
effective remote. Pulls and publication still require a successful fetch.
Live GitHub verification and end-to-end satellite clone cancellation remain.


Call open_github(dir) at startup. Keep session() for the listener lifetime and
route repository work to serve(state,config,work,live). Account reads use
the Construct vault’s unscoped github.token and the gateway’s verified TLS.
When the key is absent, session_account asks gh for github.com with prompts
disabled and reuses the result for ten minutes. A local gh fixture checked
the hostname and prompt settings. Background Watch and Autopilot reads use
the watch quota floor. CachedGitHub scopes REST and
GraphQL reads to one credential. Read-only pages can reuse an hour-old
entry on transport failure or rate limits. Fresh checks, mutations, diffs,
permission errors and invalid replies do not use this fallback. On a numbered satellite read of a watched pull,
the Construct batches up to 32 watched numbers from the same project.
The shared cache keys the sorted query by account and repository. Fresh
inspections skip the batch. The pull_feed job polls notifications and falls back to issue
events. It periodically checks linked pulls even without hints. GitPrRefresh
on the owning satellite reads the batch through its authenticated uplink.
ThreadPrUpdated reaches the app, scheduler and Autopilot. Watch marks and
queued messages commit together. Autopilot makes fresh inspections and its
questions go to the Inbox. A loopback CLI with a fake HTTP transport mirrored
a failed check, review and merge without a refresh command from a client.
Named swarm lists intersect the newest 100 results with the current crew
before applying the requested limit.

The repos subject handles authenticated fetch, forge, review, issue and pull
uplinks. Each requires a current link generation. Project reads also check
the machine’s checkout and the recorded remote. Issue reads resolve the
thread on that machine. The same origin check protects create and publish.
The CLI handles clone.start, returns machine IDs on clone.list and removes
a pending clone only after the satellite confirms cancellation. Thread moves
recheck the URL and key under the placement lock and wait for the attached
checkout to appear in the mirror.
A disposable satellite registered on loopback, received the signed-out
forge reply and was refused fetch and pull reads for an unknown project.
It also attempted publication and creation without a pending forward.
The Construct refused both.
