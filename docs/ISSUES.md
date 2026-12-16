# Issues agents file

Status: built (I1, 2026-12-15): the `issues` subject, `feedback.*`, `ftll_issue` with scrubbing and
dedup, the per-turn nudge (#75), the Issues screen (#79), and the swarm, hub, automation and Board
links with a real gateway e2e (PR 3).

The user, 2026-12-15: "we want this in our swarm implementation! a way to file issues!"

## 1. What it is

Agents hit friction all day: a tool that fails, a missing permission, a stale shim, a flaky
command, config that fights other config, an FTLL bug. Without somewhere to put it, that friction
is lost when the turn ends. An issue is the agent saying "this got in my way, here's what I did
about it". It's written once, deduplicated, and triaged by a person or a captain. Across a fleet,
the issues become the to-do list for the harness and the machines.

Issues are not Board tasks. A task is project work an orchestrator assigns; an issue is friction a
worker reports. They link: an issue can become a Board task (PR 3). They are not GitHub issues
either (`ftll_protocol::issues`, N3): these stay on the construct.

## 2. The agent's side: `ftll_issue`

Every thread agent on every satellite gets it, listed with the other `ftll_*` tools.

| Action | Takes | Does |
| --- | --- | --- |
| `report` | `title` (≤ 200), `intent` (≤ 1000), `details` (≤ 8000), `workaround` (≤ 4000, optional), `priority` 0 to 3, `tags`, optional `cause`, `decision` and `regression` | Files an issue, joins a match or returns its merged fix |
| `search` | `query` | Open issues and merged fixes in this repository, best first |
| `comment` | `issue`, `body` | Adds a comment |
| `workaround` | `issue`, `body` | Adds a comment marked as a workaround |

The fields and limits follow the `submit_feedback` tool the user pointed at. The tool's
description says what a triager sees (the machine's health, the workspace, the revision and the
thread ids, never the conversation) and asks the agent to redact only secrets.

**Context comes from FTLL, never from the agent.**
- The caller's thread, project and machine come from the link.
- The satellite reads the checkout (folder, branch and abbreviated revision) when it forwards an
  `ftll_issue` call (`ToolCall::checkout`). Arguments can't set it.
- The construct adds the backend and model, the named swarm if any, and the machine's health at
  that moment (its status and its backend's last health line).
- The conversation is never attached.

**Dedup.** In the same repository, a report joins an open issue if their causes match or their
titles share at least 60% of their words after dropping short and common words. The reply names
the issue. Its workaround becomes a comment marked as one. The duplicate check and the write
run in one transaction under the construct's lock, so two agents reporting at once end on one issue.

**Rate.** A thread files at most 6 reports and comments in 10 minutes. Past that, the tool says so
and tells the agent to carry on with its task. If the fix already merged, a new report gets the
PR link. Set `regression` only after reproducing the problem on a revision with that fix.

**The nudge.** Every thread's per-turn context, next to F1's fleet line, carries one line: report
friction outside your task once with `ftll_issue`, with the workaround if you found one, then
carry on.

## 3. Secrets out, traces in

Before anything is stored, every text field of a report or comment is scrubbed:
1. **Known values.** Every secret the construct holds: those kept by reference (K2's store), the
   accounts' keys and tokens (BYOK), and the loadouts' secrets, each replaced by `[redacted]`
   wherever it appears. If the secret store holds references but won't answer (locked,
   unavailable, not authorised), the report is refused rather than stored unchecked. The agent is
   told to try again once the vault answers.
2. **Token shapes.** Provider keys (`sk-…`, `ghp_…`, `github_pat_…`, `glpat-…`, `xox?-…`, `AKIA…`,
   `AIza…`), JWTs, private key blocks, `Bearer` and `Basic` credentials, passwords in URLs (the
   scheme, user and host stay), and `password=`, `token:` and `api_key=` style values.

Internal names, hosts and paths stay: they make a failure traceable.

## 4. The people's side: `feedback.*`

`issue.*` on the wire is already N3's GitHub issues, so these commands are `feedback.*`.
- `feedback.list {query}` and `feedback.get {seq}` need `read`. A page carries the counts beside
  the list (open, closed, per status) and the side panel's figures: reports by model and by
  machine, how many open issues have a workaround, priority counts and tags.
- `feedback.triage {seq, status, priority, tags}`, `feedback.comment` and `feedback.merge {seq,
  into}` need `operate`. A merge moves the duplicate's reports and comments onto the other issue
  and closes it. Merged duplicates leave the lists, but their number still opens them.
- Every change runs once per request id: a resend replays its first outcome.

Statuses are triage, todo, in progress, blocked and closed. Priorities go from 0 (urgent) to 3
(low).

## 5. The Issues screen

It has its own rail entry, after Machines. That's a reversible call: a screen of its own, because
issues span every project and machine.
- **The list.** Search; Open, Closed and All with their counts; a chip per status, with its count,
  that narrows the list (press again to widen it); Workarounds only; and sort by Newest or
  Priority. Each row shows `#seq`, the status mark, the priority, the title and how long ago. A
  second line shows the reporter ("model on machine"), the number of reports when there's more
  than one, the Workaround mark, comments and tags. Triage is the one amber mark, because it waits
  on a person, and a status chip with nothing in it shows no mark.
- **The side panel.** Reports of open issues by model and by machine, as meters; the share that
  came with a workaround; open issues per priority; tags. It hides while there are no issues.
- **An issue's page.** Status and priority as segmented controls, tags as a field, then what the
  agent was doing, what happened (in mono, as quoted), the workaround, and each report with its
  machine's health, branch and revision, folder, and Open thread. Comments come last.
- Answers are bound to their request: an older list answer never replaces a newer one, and an
  issue's answer shows only while that issue is open. A change reads the list again.

## 6. Issues in swarms

- **The hub hears of it.** A new issue (not another report of an open one) is an `issue_filed`
  event in its project hub's inbox, only when that hub is on. The PM wakes as it does for other
  events.
- **Automations.** `issue_filed` is a trigger: a project's automation can start a thread or wake
  its swarm when an agent files an issue. It shares the Board triggers' guard of
  30 fires an hour, and a thread an automation started never fires that automation again.
- **Swarm status.** `ftll_swarm status` lists each batch's `issues_filed`, and a batch's report
  ends with the issues its threads filed.
- **Triage by a swarm.** A project hub's PM or a named swarm's captain whose settings say
  `triage_issues` gets `triage` and `merge` in `ftll_issue`. Other agents are refused. People can
  always triage on the Issues screen.
- **A Board task.** "Make a task" on an issue's page makes it a task on the Board of the project
  that first hit it. The task is titled `Issue #N: …`, with the intent, the details quoted and the
  workaround in its body, and labelled `issue` plus the issue's tags. The Board commits
  the task and the issue link together. A second press or a resend lands on the same task.
  The issue shows `Board task #N`. When the task is done, the page offers to close the issue.

### Automatic cleanup

Construct groups reports by repository. A checkout without a known remote uses its project id.
A matching title or a matching cause joins the open issue. Each new reporting thread raises its
priority one step. P0 and P1 qualify for cleanup, as do three independent reports. Lower priorities
stay in the digest. Reports about spending or architectural changes go straight to a decision.
The card links the evidence and explains what each choice changes. Only a person can answer.

Automatic cleanup defaults to on. Construct must be running. Pause holds new work. If the
project swarm is asleep, Construct asks once to activate cleanup for that repository. The card
lists the waiting issues and daily cap. Approval covers future reports. Declining turns automatic
cleanup off. Construct creates the project swarm with the goal "fix the friction agents report"
when it first has work. An existing swarm keeps its goal. Each accepted issue gets one
low-priority Board task and one project-owned batch. Its single worker gets a fresh worktree and
the usual PR review. Cleanup admits at most two starts per repo per UTC day, within Construct's
own limits. A budget decision can defer work or leave it for manual triage. It cannot raise a cap.

Construct records the assignment before dispatch. Replay uses the same task and batch.
A worker's message or a completed task alone cannot close the issue. Construct waits for
the worker's linked PR to merge, then records the link. Agents see that fix when they search or
report the same problem again. The original report stays private.

## 7. Not built (on purpose)

- **Exporting an issue to GitHub.** It's outward-facing, so it would happen only when a person
  presses it, only to the project's own repository, and never automatically.
- **Sharing issues across constructs.** One construct's issues stay on that construct.

## 8. Tests

- `cargo test -p ftll-commander --test it tools::issues::`, with two satellites on the scripted
  backend calling `ftll_issue` over their satellites' MCP endpoints:
  - a report is filed with FTLL's context, including the satellite's branch and revision;
  - the same problem from another machine joins it, a different one opens another, and `search`
    finds the first;
  - the app lists and reads them;
  - a person triages and merges;
  - a looping agent is cut off;
  - a locked vault refuses a report;
  - a canary secret and a bearer token appear in no reply and no issue row, while hosts and paths
    stay.
- `tools::issues::an_issue_reaches_the_swarm_and_becomes_a_board_task`: with the hub on, a filed
  issue lands in its inbox and fires `issue_filed`. The PM, given triage, triages and merges,
  while a worker is refused. Make a task runs once, and the task finishing shows on the issue.
- `swarm_simulation::cleanup_survives_lost_replies_and_a_crash_after_the_merge` covers one
  activation for multiple reports, Pause, the daily cap, a lost worker reply, a late PR link,
  a mismatched branch, a restart after merge and a cancellation before dispatch.
- `tools::chief::cleanup_decisions_respect_repository_settings_and_only_people_can_answer`
  checks repository boundaries, retries, agent refusal and stale decisions over live links.
- `cargo test -p ftll-commander --lib feedback::` covers the scrubber's shapes, and what it keeps.
- **Real** (`scripts/e2e/issues.sh`, `e2e_issues::`): `ftll construct` and a satellite with its
  own `opencode serve`, on the user's gateway through BYOK.
  - A worker runs a deliberately broken `check.sh` that prints a secret the construct keeps, and
    files one issue with a workaround.
  - A second worker joins it as a second report.
  - The canary is in no reply and no issue row; the host and path stay.
  - A person makes it a Board task.
  - 2026-12-15, `claude-haiku-5-5`: one issue, two reports, the workaround, then task #1, in 29 s.
    In that run the model wrote `[REDACTED]` over the key itself before calling the tool. FTLL's
    own scrub of a known secret is proven by `tools::issues::agents_file_issues_that_dedupe_scrub_and_triage`.
- `cargo test -p ftll-cli --test it up::cleanup::two_reports_one_reviewed_fix -- --ignored --nocapture`
  uses OpenCode with the configured gateway, a disposable Git remote and a local fixture for
  GitHub PR metadata. The test checks the pushed branch before it fast-forwards the remote.
  It makes no public PR.
  - On 2026-12-16 the run took 65.36 seconds. Two agents reported "Slow CI" at P2. Construct
    grouped them into one P1 issue and asked once to activate cleanup. After approval, a third
    agent removed a duplicate build in its own worktree. Only `check.sh` changed. The issue
    stayed open until the merge reached the worker's PR mirror, then closed with the PR link.
    A separate $20 monthly subscription stayed in the decision queue without a Board task.
- `cargo test -p ftll-ui --lib feedback::`: the rail opens the screen; a stale list answer is
  dropped; scope, status and sort filters; an issue's page; triage; a comment sent and cleared;
  Open thread. Scenes: `fleet-issues`, `fleet-issues-page`, `fleet-issues-empty`.
