# Git services

Run on blocking workers with a trusted repository directory. Pass canonical absolute paths only. Each process pins its working directory through spawn. Keep project identity stable across multi-command operations. Satellite core: own workspace locks, resolve projects, persist approvals and keep GitActionDone even when a later step fails.

| Rust satellite source | Blood and remaining work |
| --- | --- |
| git/mod.rs | run.blood and status.blood expose repository operations. Satellite core: dispatch and subscriptions. |
| git/run.rs | run.blood launches Git with bounded output and deadlines. cwd.blood walks without symlinks and launches from the held inode on macOS or descriptor on Linux. |
| git/ops.rs | status.blood, refs.blood, history.blood and changes.blood provide status, refs, commits, branch creation and switching, worktrees and tree diffs. comparison.blood compares branches, commits, turns and working trees, including grouped paths. Satellite core: supply checkpoint sets and store returned diff blobs. |
| git/parse.rs | status.blood, refs.blood, diff.blood and history.blood parse Git output. |
| git/checkpoint.rs | changes.blood captures a private index and history.blood pins a tree. Satellite core: checkpoints by event and run. |
| git/selection.rs | selection.blood and changes.blood check literal paths and construct selected trees. Satellite core: validate selections against a current plan. |
| git/restore.rs | restore.blood plans one checkout and restores or deletes paths. exchange.blood stages complete grouped worktrees, checks both snapshots and exchanges roots atomically. Reverse the pair for undo. Satellite core: journal and recovery. |
| git/actions.rs | actions.blood runs combined actions with approval before staging, revalidation after commit and pinned push previews. drafts.blood builds bounded prompts and parses model output. Satellite core uses git_draft.blood for text generation and git_actions.blood for approvals, journals, publication and PR creation. |
| git/hooks.rs | hooks.blood previews, fingerprints, validates and runs reviewed hooks. Satellite core: approval persistence. |
| git/workspace.rs | run.blood and workspace.blood validate and manage worktrees with request markers. checkout_pr fetches GitHub and GitLab refs or verifies the Construct tip against the reviewed head. |
| git/group.rs | group.blood validates grouped checkpoint identity. create_group.blood records request intent and validates nested linked checkouts on retry. Satellite core: ordered locks and ownership. |
| git/cleanup.rs | repos.blood checks upstream and base ancestry. parking.blood verifies ownership, protects untracked files, and reopens the saved branch or stages a complete group. Single checkouts can discard ignored build output. Ignored .env and .envrc files and their dotted variants block removal and produce a log entry. Groups keep all ignored files. Satellite core uses satellite/parking.blood for hourly eligibility, ordered locks, durable branch markers and reopening before use. |
| git/retire.rs | retire.blood checks unmanaged files, renames the root, repairs linked paths and removes each worktree. Satellite core: lock the layout, check ownership and persist parked branches before removal. |
| git/watch.rs | watch.blood coalesces Git directory changes over 150 ms. Satellite core shares the listener in git_events.blood, with subscription delivery, turn completion, focus refresh and a 30 second fallback in git_watch.blood, git_checkpoints.blood and service.blood. |
| git/create.rs | publish.blood checks origin, branch, HEAD and hook approvals before first publication. Satellite core: create the repository and register the checkout. |
| git/preview.rs | preview.blood computes outgoing range digests, stats and summaries. |
| git/publish.rs | publish.blood runs approved hooks against a private receiver and checks tracking updates. send.blood stages bundles. Satellite core: Construct transfer. |
| git/pull.rs | repos.blood initializes and fast-forwards. Satellite core: fetch through Construct and schedule auto-pull. |
| git/upstream.rs | repos.blood checks expanded and saved GitHub URLs. Satellite core: Construct routing. |
| git/forge.rs | forge.blood bounds gh and glab calls. pr.blood parses GitHub check and summary fields. github.blood lists and updates reviews and issues, loads stack and comments, and creates pull requests. Satellite core: cache sign-in and route managed calls through Construct. |
| git/gitlab.rs | forge.blood pins the host and project. gitlab.blood selects, lists, reads, creates and updates merge requests. Unsupported GitLab actions return Unsupported. |
| git/issues.rs | issues.blood lists, reads and updates GitLab issues. Satellite core: thread links. |
| git/pr.rs | pr.blood converts GitHub summaries. page.blood reads remarks. refresh.blood deduplicates checks and comments and computes read delays. gh_detail and linked_source retain comment URLs for ReviewDetail.report outside the protocol 156 page. Satellite core: tick every five seconds, limit to 50 reads with 25 concurrent requests, persist seen marks with wakes, schedule discovery, link threads and track rate limits. |
| git/review.rs | review.blood bounds patch previews. page.blood reads review rows, comments, checks and file details. Satellite core: guide orchestration. |
| git/review/details.rs | review.blood reads stacks and line comments. |
| git/review/source.rs | page.blood combines Construct review records. Satellite core: fetch and verify the head. |
| git/review/guide.rs | review.blood builds bounded guide prompts and binds results to supplied paths. Satellite core: model calls and head revalidation. |
| git/autopilot.rs | Satellite core: composer gates, PR locks and scheduling. candidate.blood creates a detached checkout at the Construct commit. |
| git/autopilot/checks.rs | candidate.blood selects checks, gates launch on trust, runs a cancellable process group and revalidates the checkout and push hooks. Satellite core: check the lease each poll, abort children and dispose of the candidate. |
| git/autopilot/turn.rs | Satellite core: session guard, movement and agent dispatch. candidate.blood creates and discards worktrees. |
| repos.rs | repos.blood lists heads and applies bundles. send.blood excludes known commits in one batch. receive_bundle stages new repositories beside the destination and publishes by rename. Satellite core: blob ownership, locks, registration and migration. |
