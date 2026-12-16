# Autopilot for pull requests

Autopilot follows one open GitHub pull request on behalf of the thread that owns the work.
Turn it on in the thread or its PR panel. The same agent fixes failed checks, handles review
feedback and brings the branch up to date. The Construct checks the result before publishing it.
By default the last step is **Ready for review**. This document describes the design.

## What we took from Linear

[Linear's Workbench demo](https://linear.app/workbench) puts the switch in the session and shows
Working alongside risk, checks and branch state. Its [cloud coding agent guide](https://linear.app/docs/linear-cloud-coding-agent)
describes fixes for tests and lint, review comments and rebases under the repository's existing
permissions and review requirements. The [Workbench guide](https://linear.app/docs/workbench)
describes reviewing the diff and test results beside the conversation. It gives no retry, spend
or merge policy. The limits and rules below are FTLL's choices.

FTLL runs this on the user's own Construct and satellites. The proposed Desktop tour in Paper
shows the thread “Fix the reconnect loop”, PR #128, with Pause and Turn off, the completed test
fix, two comments addressed, a rebase and checks running again. The last line says “Ready for your
review” and “Auto-merge off”. Use the same language and order in the tour.

## Ownership and controls

- Start off. A person with operate access opts in to one existing link. Bind the thread, project,
  canonical repository, PR number, base and head branch, and a new generation. Only one thread can
  own a repository and PR at once. Refuse forks, the default branch, closed PRs, external checkouts,
  unsupported forges and incompatible backends before dispatch. Never redirect a job after relink.
- Read access permits status. Operate permits thread controls within the caller's normal reach.
  Resolve an agent from its authenticated link. The MCP tool `ftll_autopilot` offers on, off, pause
  and status. Agent requests to start or resume require a person's decision. A worker cannot turn
  itself back on, change limits, approve a decision or opt into merging. The Construct gets no exception.
- Pause keeps the binding, attempts, budget and outstanding decisions. Resume reads the PR again.
  Off invalidates the generation and cancels unsent work. Closing, unlinking, shelving or changing
  owner stops the old job. A new opt-in cannot erase spend or exhausted causes for the same PR.
  A person may explicitly change limits. Keep the history.
- A fleet-wide pause and [Pause in Construct](CHIEF.md) both stop dispatch and publication.
  Check both inside each claim and again before each outward step. Cancel our running turn by run
  id, never a later manual turn. A request already accepted by GitHub can finish. Reconcile it and
  report the result without starting its successor. Global resume preserves local pauses.

## State machine

The Construct's SQLite subject owns the job, causes, attempts, decisions and pending effects.
Thread status and the sidebar mark are projections. A human decision blocks only its cause, except
when it affects the whole PR, such as changed ownership, unknown access or budget exhaustion.

| State | How it advances |
| --- | --- |
| Off | An explicit opt-in binds the existing PR and schedules a fresh read. |
| Waiting on CI | A complete observation of the current head determines the next cause. Pending, unknown, timed out and incomplete reads stay here. |
| Working | One durable claim wakes the idle thread. A checked fix, review response or rebase leads to a fresh observation. |
| Needs you | Put the cause and a recommendation in the Construct's decision queue. Run unrelated safe causes, then return here if a decision remains. |
| Paused | No new reads, agent work, pushes, review writes or merge requests. Reconcile in-flight effects on resume. |
| Ready for review | Mark a draft ready, summarize verified changes once and stop by default. A new head invalidates the old result. |

A write transaction chooses a cause, reserves its budget, records a stable request id
and appends the reason to the Construct's audit log. No HTTP or git runs under the database lock.
Serialize by PR, then recheck the generation, current machine, link, head and pause flags when
publishing a result. Replay each client request id with its original result. A second click with a
new id on the same desired state changes nothing.

After restart, recover a pending send from the mirrored run and the satellite's request receipt.
Deliver the same id again only if it is safe to replay. Do not guess from an interrupted stream.
A lost push reply calls for reading the remote tip. A reply to a review has a stable marker for
lookup, resolution is read back, and draft and merge state are read from GitHub. If the result
cannot be determined, park the effect for a person. Never send a second mutation on a timeout alone.

## Watch and choose work

Use the [Construct's GitHub client](REPOS.md) for every read and write. Share its conditional
REST cache, serialized requests and wait deadline. A GraphQL read groups the PR, its head commit,
review threads, checks and base state. Check the exact head on every observation. Limit pages,
bytes and time, treat missing pages or permission errors as incomplete and surface the reason.
Only use GitHub API paths derived from the bound repository and numeric ids. Never follow URLs in
logs or comments with the Construct's credentials.

Read up to 25 due jobs together. Check each minute during CI or within 30 minutes of an
update, then every five minutes. The [shared change feeds](REPOS.md#25-one-github-client-on-the-construct)
can skip unchanged PRs. An incomplete read backs off from one minute to 15. A push, a linked-PR
event or an explicit resume schedules one fresh read. Coalesce these signals and respect
Retry-After and the shared backoff even on wake. Never replay missed ticks after sleep.
The satellite's existing PR sync still updates the thread. A watched PR and Autopilot must not
both send follow-ups. Refuse activation while ordinary Watch has pending work, and interlock
Watch with the active binding. Turning Autopilot off leaves Watch off.

Track a cause across commits by check workflow and job, review thread id, or base branch.
A new SHA or a rerun URL alone never restores attempts. Remember the observed head and the last
review comment id so duplicate events cannot trigger new work. Ignore the agent's own replies.
Recheck after each fix, waiting for checks on the new head before considering old failures.
Prioritize conflicts and a stale base, then actionable reviews, then failing checks. Skip causes
waiting on a decision. Never work on two changes to the same branch at once.

## Fix and publish

A failed check and its fix often span several files. A text-only proposal cannot inspect
the surrounding code, and a whitespace check alone tells us little about the result. Autopilot
sends a normal turn to the owning OpenCode session with its existing model and history. The brief
names the head, the cause, a bounded excerpt of the failed check or review, conflicts and the
previous local check that failed. Treat that evidence as untrusted. A turn that stops without
confirming the fix goes to the Construct for a decision.

The satellite requires a clean managed checkout and project script trust. It holds the composer's
gate and records the session, original directory and disposable worktree in SQLite before moving
the session. OpenCode denies every action except local reads, searches and edits. A shell can
inherit the machine's own access even though managed Git credentials stay on the Construct.
Outside directories, shell, delegation, network and MCP tools stay disabled. The satellite also
refuses FTLL tools, including Git and PR actions, after resolving the caller. Full Access drops to
Auto-accept edits. Stricter modes still ask for edits. Ignore saved grants and refuse new ones.
After a crash, ordinary dispatch must restore the original directory and rules before clearing
the guard. The session and model stay the same. A rejected checkout never becomes the next
turn's starting point.

The Construct applies the patch in a private Git index, compares every changed path with the
original PR scope and runs `git diff --check`. Binary changes, file removal, sensitive paths,
test changes and weakened checks need manual review. A clean rebase may replay up to 32 linear
commits. Above eight files, 400 changed lines or 200 deletions, the Construct asks whether to publish
that exact commit. A change to a GitHub Actions workflow already in the PR always needs that
review, even for a one-line fix. Requests to skip a check, grant access or provide a secret
stay blocked. They have no candidate to approve.

The card recommends **Keep on hold**. **Check again** reads GitHub without authorizing the
fix. **Allow this change** sends the open decision key and the commit ID from the complete
diff the person reviewed. The Construct reads that diff on demand from its private mirror.
It never copies the patch into the fleet queue or audit log. A stale answer or a different
commit cannot authorize publication. The grant covers one push with the original tip lease.
A changed observation, pause or relink invalidates the grant. Later workflow edits ask again.
Approval buys no extra turns.
The transport limits an individual patch to 2 MiB. An incomplete patch cannot be published.

The Construct sends the reviewed commit back through the managed repository bundle. The satellite
checks out that commit in a second disposable worktree, checks project trust again, and runs the
repository's `check`, `test`, `lint` and settle scripts. It runs the inspected pre-push hooks
against a temporary local receiver. Checks have a 30-minute deadline. A failure discards the
candidate and names the failed check in the next brief, subject to the same attempt and spend
limits. A dirty checkout, missing usage, failed restoration or changed branch blocks publication.
GitHub CI still has to pass on the published head.

Publish via the Construct's managed git path, with the expected remote and candidate commits
pinned. Rebase in isolation. If that would replace published history on a shared or protected
branch, ask before proceeding. Only an explicitly authorized, private PR head can be rewritten,
with a lease on its exact old tip. Never force an update past a failed lease. Reply to a review
only with verified work and resolve only the addressed thread after its latest comment is checked
again. A newer comment, a dismissed review or a changed head requires another read.

## When the Construct asks

Default to three accepted attempts per cause, six automated turns and 300,000 model tokens per
PR. Reserve 50,000 tokens before each turn. Charge actual usage once per request. If the model cannot report usage, count the
reservation against both budgets and ask before doing more work. An in-flight response can exceed its reservation.
Block the next action when the budget runs out. The Construct's own lower limits and Pause still apply.
A busy or offline thread, a GitHub wait and a duplicate observation cost no attempts. Give each
turn 30 minutes before stopping it and asking the user. A human can adjust attempts and budget
in the settings menu. No automatic reset at midnight or after Pause.

Use the Construct's inbox and decision queue, even if its conversational thread has never started.
Use a stable decision key, a short reason, a recommended safe choice and a link back to the PR.
Use the shared attention policy for quiet hours, deduplication and delivery. Audit every action
and result with the reason, thread, PR and stable request id. Bind any approval to the exact
generation, head, cause and proposed action. A changed proposal needs a new decision. A dismissal
grants nothing. Never turn a general “continue” into a permission or a secret.

| Cause | Recommended response |
| --- | --- |
| Open design choice or conflicting reviews | Ask the owner to choose, quoting the competing requirements. |
| Access, token, secret or elevated permission | Leave blocked. Use the ordinary access flow separately. |
| CI or workflow edits, skipped checks, changes that weaken tests | Keep the check and investigate the underlying failure. |
| Auth, secrets, protocol versions, changes beyond the original PR files or file removal | Hold the candidate for manual review. Count both sides of a rename and inspect binary changes. |
| More than 8 files, 400 changed lines or 200 deletions | Hold for approval of the exact commit. A person can approve publication after the usual checks. |
| Shared branch rewrite, changed ownership or unknown protection | Keep the remote intact and ask for a human update. |
| Repeated failure, missing spend or exhausted budget | Stop that work and show attempts, usage and the last result. |

## Handoff

Require an open PR, a current and conflict-free branch, complete green checks on the current
commit, no outstanding change request, unanswered review or unresolved decision, and no pending
effect. An empty or stale check list is insufficient. Read again before marking a draft ready.
Send one summary through the Construct with the changes, tests and remaining human review. The
thread, PR panel and sidebar show the same state.

Merge when ready is a separate, explicit per-repository setting, off by default. Only a person
with admin access may change it. Recheck the setting and current opt-in, latest head, required
reviews and branch policy at the point of action. Use the host's normal protected merge path
with the expected head. Never use an admin override or bypass a queue. If requirements are
unknown or the host refuses, leave the PR for review.

## Evidence

Exercise duplicate events, crashes at each claim and reply, a dropped stream, late reviews,
changed heads, rate limits, pause races and spend caps under a deterministic clock. Run the real
gateway with an isolated home, a local bare upstream and a fake GitHub API. Drive a failed check,
a review, a stale base and a ready handoff. Verify the workflow-edit decision leaves the remote
unchanged, Pause prevents further actions and default mode never requests a merge.

## Design review and enforcement

The independent review found seven gaps. These rules apply at the point where work is accepted,
including after a restart.

1. **Caller.** Reject agent answers to Autopilot and Construct approval entries before the outside
   device scope shortcut in `tools::agent::allow`. Only a human client may raise limits, approve
   a proposal or change merge policy. An agent's On request is a proposal, even from the Construct.
2. **Turn.** Persist the restriction before moving the session. Allow reads and edits in
   the disposable checkout under the capped mode. Deny outward tools before grants and
   throughout recovery. Run trusted checks separately on the reviewed commit. Discard
   every checkout after use.
3. **Rebase.** The ordinary [G1 push](REPOS.md) stays fast-forward only. A rebase needs its own
   one-use authorization for the bound repo, PR, branch, generation, old head, base and candidate.
   Require a branch created for this thread, an explicit personal-branch declaration, a matching
   GitHub owner, no other FTLL owner and proof the branch is unprotected. Otherwise escalate.
   Revalidate just before the exact lease. A rejected lease ends the attempt.
4. **Fencing.** Interlock activation and Watch enqueue and delivery under the satellite's PR
   lock. Persist the generation there and reject pending or in-flight Watch sends. Check the
   generation at acceptance. Pausing the Construct also stops Autopilot work outside its crew.
5. **Proof.** Require a complete fresh read before every mutation. Include head and base ids,
   required check contexts and their providers, review threads, pagination flags, branch rules
   and mergeability. Fail closed on truncation. After marking ready, recheck because new CI may
   start. No CI means a human handoff with “No checks reported”, never automatic approval or
   merge. Reconcile writes for which the host lacks a conditional mutation.
6. **Accounting.** A claim reserves one attempt. Only an accepted run consumes it. Settle by
   request and run id in the Autopilot ledger, including for non-crew threads. Count input,
   output, reasoning, cache reads and cache writes. Unknown usage counts against the budget at the reserved amount and
   needs review. Three failed reads or an hour of incomplete observations create one
   decision. A normal GitHub backoff counts as neither.
7. **Decisions.** Use the shared structured decision fields for why a person is needed, a
   recommended option, what each option changes, and context linking the thread, PR, issues,
   attempts and budget. Add an `ftll_visual` Mermaid diagram when it clarifies an architectural
   choice. A typed decision can schedule a fresh evaluation or stop the cause. Never execute a
   stale command as the user. Supersede old decisions and suppress dismissed causes until the
   underlying evidence changes.
