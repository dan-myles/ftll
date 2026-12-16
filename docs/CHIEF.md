# Talk to your construct

The app calls your chief of staff **Construct**. The code and protocol call it the **chief**.

There is one Construct. Each project or long-running body of work has one swarm.
Its orchestrator (the PM) is that project's chief of staff. Construct sends work to the
orchestrator, who plans it, delegates to workers and decides what goes on the Board.
A body of work can span repositories. The wire still calls a finite batch `swarm.launch`
and uses `captain` for the persistent orchestrator machinery.

## 0. The ask

> "we should have a way to start threads on the construct that have no project, but this is more of
> a bot system, we need to be able to TALK to our construct! this is a master thread sort of like a
> swarm that coordinates our swarms, that also dreams etc, its basically as swarm for our swarms or
> what a chief of staff would be like, think about this thoroughly please, has to be done well!"
> (the user, 2026-12-15)

Construct gives the user one conversation across projects. Each swarm keeps its own memory,
Board and lead (§3 of [COMMANDER.md](COMMANDER.md)).

## 1. What it is, and what it is not

**It is** the same mechanism as every other orchestrator (COMMANDER.md §3.1): an OpenCode thread
with a role. Its state survives thread rotation and is available through FTLL’s MCP tools. A
person talks to it directly across projects. Its policy sets what it can do alone, when it must
ask and which events can interrupt the user.

**It is not**:
- **A model in the construct.** The construct never runs a model. The chief's thread runs in
  OpenCode on a satellite, like a PM's.
- **A worker.** It never edits a repo or runs a shell in one. It coordinates the leads of the swarms, under the
  same `ftll-captain` profile as PMs and captains (read, search, web and FTLL tools; edit and shell
  denied), enforced by permissions, not by prompt.
- **A replacement for PMs and captains.** Projects keep their PMs, memory, Board and dreams. The
  chief coordinates them; it does not absorb them.
- **A super-user.** It holds the user's `read` and `operate` reach across every project, never
  `admin`, and every outward or irreversible act becomes a decision for the user (§7).

## 2. What others do, and what we take

**Orchestrator-workers works, at a cost.** Anthropic's research system (a lead agent planning and
delegating to parallel subagents) beat a single agent by 90.2% on their internal eval, and the
authors attribute most of the gain to spending more tokens; multi-agent runs cost several times a
chat's tokens. They found the lead must say exactly what each subagent should do (objective, output
format, tools, boundaries) or work is duplicated, and that effort has to be scaled by explicit rules
(one agent and a few calls for a fact; many for research). Long tasks save essentials to external
memory before the context fills.
[Anthropic, How we built our multi-agent research system, 2025](https://www.anthropic.com/engineering/built-multi-agent-research-system);
[Building effective agents, 2024](https://www.anthropic.com/engineering/building-effective-agents)
("find the simplest solution possible, and only increase complexity when needed").
*We take:* delegation briefs with objective, output, scope and stop condition; explicit effort
rules in the chief's charter; budgets in tokens, because cost is the failure that arrives first.

**Most multi-agent failures are organisational, not model failures.** MAST classified 1,600+ traces
from seven frameworks into 14 failure modes: specification problems (about 42%: disobeying the
task, step repetition, losing history), inter-agent misalignment (about 37%: conversation resets,
not asking for clarification, derailment, ignoring another agent's input) and weak verification
(about 21%: premature termination, no or incorrect checking). Its conclusion: better models will
not fix the taxonomy; organisation structure has to.
[Cemri et al., Why Do Multi-Agent LLM Systems Fail?, NeurIPS 2025](https://arxiv.org/abs/2503.13657).
*We take:* the chief never relays a task by paraphrase alone (it links the source: the issue, the
Board task, the thread); a follow-up ledger so nothing it delegated is forgotten; verification as a
step it owns (a delegated job is not done until its result is read).

**Share context, or don't split.** Cognition argues that agents working in parallel on parts of one
deliverable make conflicting implicit decisions, and recommends one thread with continuous context
unless a split is unavoidable; their 2026 follow-up keeps that objection but endorses
map-reduce-and-manage and review loops with a clean reviewer context.
[Cognition, Don't Build Multi-Agents, 2025](https://cognition.com/blog/dont-build-multi-agents);
[Multi-Agents: What's Actually Working, 2026](https://cognition.com/blog/multi-agents-working).
*We take:* the chief delegates **whole jobs** to the owner that already holds their context (the
lead of the owning swarm), never fragments of one deliverable across owners.

**A ledger and a stall counter beat a free-running supervisor.** Magentic-One's orchestrator keeps a
task ledger (facts, guesses, plan) and a progress ledger asked every step: done? looping? making
progress? who next? A stall counter past 2 forces it out of the inner loop to reflect and replan;
ablations found the ledgers and the replanning each load-bearing.
[Microsoft Research, Magentic-One, 2024](https://www.microsoft.com/en-us/research/articles/magentic-one-a-generalist-multi-agent-system-for-solving-complex-tasks/).
*We take:* `NOTES.md` as the task ledger and a follow-up table as the progress ledger; a stall rule
(the same follow-up woken three times with no change is escalated to the user, not retried).

**Context rots with length.** Every one of 18 models tested got worse as input grew, at every step,
and worse still with similar-but-irrelevant distractors; conversation-memory tasks degraded around
113K tokens.
[Chroma, Context Rot, 2025](https://research.trychroma.com/context-rot).
*We take:* the chief's session rotates on turns and hours like a PM's, and earlier (it accumulates
cross-project chatter fastest); every wake carries a bounded "Today" block, not history.

**Manager pattern, with humans for high-risk actions.** OpenAI's guide recommends one manager agent
that keeps control and the user while calling specialists as tools, and human intervention on two
triggers: exceeding failure or retry limits, and actions that are sensitive, irreversible or
high-stakes.
[OpenAI, A practical guide to building agents, 2025](https://cdn.openai.com/business-guides-and-resources/a-practical-guide-to-building-agents.pdf).
*We take:* exactly those two triggers as the approval and escalation rules (§7).

**Capy's captains** plan, delegate to build threads, monitor and ship, with a digest and a drive,
and can run on the user's own devices. FTLL adopted them (COMMANDER.md §3.4).
[Capy](https://capy.ai/llms-full.txt). *We take:* the chief is a captain whose crew is the
construct's orchestrators, with the same drive, wake loop and planner rule.

**B3's coordinator and hub** gave FTLL the PM: inbox and wake loop, circuit breaker, rotation,
memory with human-signed laws, dreaming, the Outbox and its attention policy. *We take all of it,
unchanged in shape,* one level up.

**What a human chief of staff does.** Ciampa's HBR piece describes the role as making the
principal's time, information and decisions more effective: "air traffic controller", integrator,
honest broker, owner of prework and follow-up, so the principal is "always prepared and rarely
surprised", and delegates confidently "because he knew that his CoS would follow up".
[Ciampa, The Case for a Chief of Staff, HBR 2020](https://hbr.org/2020/05/the-case-for-a-chief-of-staff).
Interruptions are costly: interrupted work was resumed after about 25 minutes on average, after
2.26 other tasks ([Mark, González & Harris, CHI 2005](https://dl.acm.org/doi/10.1145/1054972.1055017)),
and people compensate by working faster under more stress
([Mark, Gudith & Klocke, CHI 2008](https://dl.acm.org/doi/10.1145/1357054.1357072)).
*We take:* the chief's first duty is to **protect attention**: one voice, batched by default,
interrupting only for what is both urgent and the user's; prepared briefs; owned follow-ups.

## 3. Failure modes and their guards

| Failure (source) | Guard in the chief |
| --- | --- |
| Delegation loops and ping-pong (MAST step repetition, derailment) | A hop count on every delegated message (§7.3); the stall rule on follow-ups; the hub's tight-loop breaker |
| Cost blow-up (Anthropic: multi-agent token multiples) | Daily token budget and caps on running threads, swarms and errands, checked by the construct before any launch (§7.1) |
| Notification spam (interruption research) | One voice; attention modes, digest by default, dedupe window, quiet hours, do-not-disturb (§6) |
| Context rot (Chroma) | Rotation at 30 turns or 12 hours; a bounded per-wake block; nothing important only in context (§9) |
| Over-autonomy (OpenAI guide) | No `admin` reach; outward and irreversible actions become decisions; Pause (§7) |
| Lost follow-ups, premature "done" (MAST verification) | The follow-up ledger, read on every wake; a job is closed only when its result is read |
| Conflicting decisions across agents (Cognition) | Whole jobs go to the owner that holds their context, never fragments |
| A chief nobody can audit | Every act it takes is an audit row with its reason, shown as Activity (§7.4) |

## 4. Where it runs, and its state

- **Its thread** runs on the construct's co-located satellite (`ftll up`), under `ftll-captain`. A
  construct with no satellite needs a captain host (COMMANDER.md §3.2), as PMs do; until one is
  online the chief is `waiting for a host`, and messages queue in its inbox.
- **Built on the captain machinery.** The chief is a captain row of kind `chief` (one per
  construct), hidden from the Swarms list. That gives it, unchanged: the orchestrator thread and
  its sessions, placement on a captain host, the wake loop with the hub's breaker and rotation, the
  accounting for existing child threads through `tool_children`, their inbox
  events, the Drive with revisions, and the per-turn instruction entry. What is new is listed in
  §13: its reach, its extra event sources, budgets, audit, follow-ups, pause and its notice owner.
- **Its own scratch project.** A thread needs a project, and projects are repositories (G1,
  [REPOS.md](REPOS.md)). The chief's thread lives in a scratch project, made with the existing
  `scratch.create` on its host (the satellite mints the id and folder, as for any scratch thread);
  the construct records the id in the chief's row and the app shows it only as Construct, never in
  the Scratch group.
- **The drive**, `~/.ftll/commander/captains/chief/` (the captain Drive's layout and revisions):
  - `AGENTS.md`: the chief's laws. Signed by a human; standing orders promoted from proposals.
  - `NOTES.md`: its working ledger (Magentic's task ledger): open work, plans, what it waits for.
  - `memory/`: Construct memory (§8): `USER.md`, `facts/`, `topics/`, `episodic/`.
  - `errands/<id>.md`: each errand's brief and result, copied in as a revisioned write (§5).
  - `reports/`: briefs and dream reports.
- **New tables** in a `chief` subject, beside the captain's: settings and state (pause, budget
  counters and reservations), the follow-up ledger, the audit log, errands, and the chief's notices.

## 5. Errands: threads with no repository

An errand is a worker thread the chief starts for work that has no repository: research, a web
lookup, drafting, summarising or comparing.

- Each errand is its own scratch project (`scratch.create`, as today: a folder under the host
  satellite's data folder), never inside the chief's drive, so
  it never loads the chief's `AGENTS.md` and its writes never bypass the drive's revisions. It runs
  under the normal worker profile with its scratch folder as its working directory. FTLL does
  not create a Git repository or a worktree for it.
- It starts from a brief the chief writes: objective, expected output (a file named in the brief,
  or the final reply), its caps, and what not to do. When it settles, the construct copies the
  brief and the result into `errands/<id>.md` as a revisioned write (actor `errand`), marks the text
  untrusted (§7.6), and gives the chief `errand_finished` or `errand_failed`.
- Construct accepts up to two active errands. Each gets up to 30 minutes and 30 turns.
  The driver interrupts work past either limit and waits for the mirror to confirm the stop.
  It records the result as `partial`. The limits include time waiting for the host or an answer.
  The satellite checks the deadline as it accepts the first message. If the link drops during
  that send, Construct keeps the slot until it recovers the receipt or confirms expiry.
- The command `chief.errand` and Construct's `ftll_chief errand` action take the same brief.
  An errand keeps the model selected in Construct when the job was accepted, even if the
  host reconnects or Construct restarts before the worker starts.
  The optional `output` is a text file name in the scratch folder. Omit it to collect the final
  reply. Use `minutes` and `turns` to lower the limits. Today lists up to 20 errands, active first.
  The returned id names the result in the Drive. An identical request while the job is active
  returns the same id. Once the job ends, a fresh request can run the same brief again.
- The Drive keeps the result when you delete the thread. The satellite removes an empty scratch
  folder when you delete its last thread. It leaves any files the worker made in place.
  Each report counts toward the Drive's 300 files. Construct refuses a new errand if the
  Drive has no room for its report. The Construct screen lists the latest errands.

## 6. Inbox, attention and briefs

### Routing an idea

Tell Construct an idea without naming a project. The conversation calls
`ftll_commander` with `action: idea` and the original `text`. Any thread or paired agent
with operate access can submit the same request. The link identifies the caller and its
project. An optional `repo` hint helps rank destinations. The receipt contains just the
idea ID. Construct must have been opened by a person and must be running.

Construct compares the idea with each active swarm’s name and goal. For a repository it
also checks the 12 most recent thread titles, the 12 most recently updated Board tasks and
the hub memory preview. A named swarm can own work that spans repositories. It contributes
its own name, goal and notes. Swarms that refuse messages are excluded. A name match
counts eight points per term, a goal match four, and a match in the other sources three.
Each source counts a term once. The caller’s project adds one point and the hint adds two.
A lead needs at least four points and a lead of three over the runner-up.

A clear match sends one message to the swarm’s orchestrator. The lead decides how to plan
and delegate, including whether to put a task on its Board. An uncertain match asks one
question with up to three candidates. With no match, the Inbox offers to plan a new swarm.
Choosing that option requests a draft scope. Creating a swarm or repository still requires
approval of the exact command.

Activity records the handoff. Undo removes an unread message or asks a lead that has
already taken it to stop. Work already done may remain. Today counts assignments still in
effect since local midnight. A repeated submission by the same caller within ten minutes
returns its receipt. Each caller can submit up to 20 new ideas a minute.

### 6.1 What reaches the chief

A fold over the construct's state, as the hub's feeder is: each source becomes an inbox event once.

| Event | From | Default |
| --- | --- | --- |
| `user_message` | the user, in the Construct conversation | wakes at once; never counts toward the breaker |
| (none) | a PM's or captain's `notify_user` | not an event: the open notices are part of Today, so the chief sees them on its next wake without doubling every notice into a turn |
| `batch_settled` | a batch the chief launched, with its rollup and the issues its threads filed | always |
| `errand_finished`, `errand_failed` | the chief's errands | always |
| `issue_filed` | I1, a new issue | only P0 and P1, or 3+ reports on one issue; the rest go to the digest |
| `fleet_event` | a machine offline with queued work, an update failed, Boat spend past 80% of its cap, a circuit breaker tripped anywhere | always |
| `pr_event` | a PR the chief's delegations opened merged, failed checks or was closed | always |
| `timer_fired` | the chief's own timers and automations (webhooks: not in v1) | always |
| `follow_up_due` | the follow-up ledger: a promise it made reached its check time | always |
| `dream_completed` | the Construct dream (§8) | always |

Only `user_message`, an answer to a decision the chief raised, and `fleet_event`s marked urgent wake
it at once. Everything else coalesces for 10 minutes (`chief.coalesce_minutes`), then wakes it with
one batch, under the hub's breaker (20 wakes an hour for the chief, the same 5-in-3-minutes
tight-loop guard, a stop after 5 failed wakes) and its alert on a trip. User messages never count
as churn but do count toward the token budget.

### 6.2 What reaches the user

The chief is the one voice. Its `notify_user` goes through the existing Outbox and decision queue
(COMMANDER.md §3.8) with the same levels and the user's attention policy (mode, digest interval,
dedupe window, quiet hours, do-not-disturb). Its charter tells it:
- **Handle it** when it can, and say so in the digest (a follow-up sent to a swarm or a duplicate issue identified).
- **Digest** what the user should know but needn't act on: swarms that settled fine, issues below
  P1, PRs merged.
- **Attention** for what needs the user today; **urgent** only for what needs the user now and is
  theirs alone (a decision blocking work, money or trust at stake, something broken for everyone).

### 6.3 Escalations

A swarm can put an urgent decision straight in the Inbox, even when Construct is paused or
offline. Construct sees the same queue in Today. Each answer goes to the lead that asked.
Construct also owns its own notices across rotations. See §7.2 for the shared format.

### 6.4 Briefs

- **Catch-up brief.** When the user comes back (the queue's existing `queue.seen` after
  `attention.away_minutes`, or do-not-disturb ending), the construct assembles the facts (what
  finished, failed, waits on them, merged, what the chief did, spend) and wakes the chief with a
  `brief_due` event; its first message in the conversation is the brief, written from those facts.
  If the chief is paused or unavailable, the construct's own fact list shows instead, so a brief
  never depends on a model.
- **Morning brief.** Open **Read** in the conversation to see the facts and the first live
  decision. The summary uses the same evidence, diagrams and recommendations as the Inbox.
  **Review decision** opens the current request. An answer on another device removes it.

## 7. Guardrails

### 7.1 Budgets (checked by the construct, before the act, under the core's lock)

| Limit | Default | When reached |
| --- | --- | --- |
| Threads the chief's delegations have running (workers, errands, threads it started in repos) | 6 | the launch is refused with the reason; the chief must wait or ask |
| Errands running | 2 | as above |
| Batches it launched, running | 2, and at most 20 items in any one | as above |
| Turns per thread it launches | 60 (errands 30) | the thread is stopped and reported `partial` |
| Tokens a day, across the chief's own turns and everything it started | 2,000,000 | at 80% a digest notice; at 100% it is paused until midnight or a person raises the budget |
| Wakes an hour | 20 | the hub's breaker alert |

**A guard, not a report.** Usage today is recorded only for runs in a swarm that is on, and only
when a run finishes, so a check against finished runs can't stop work in flight. v1 therefore:
records usage for every run in the chief's tree (its own sessions and its crew, followed through
`tool_children` and batch items); **reserves** an estimate when it launches anything (turn cap times
a per-model estimate, released or trued up when the run settles); and refuses a launch whose
reservation would cross the budget. The numbers are settings (`chief.*`) with hard ceilings the
settings cannot exceed (12 threads, 4 batches, 5M tokens).

### 7.2 Approvals: what it must ask

The chief's tool calls pass one check (the same `agent::allow` M1 built):
- **Within its remit.** Read across projects, message the responsible lead, follow up, keep
  notes and run short projectless errands. The lead owns project plans, batches and workers.
  Lower-level operate tools still enforce limits on existing launches and explicit user requests.
- **Becomes a decision:** any command that needs `admin`, and a fixed list of outward or
  irreversible acts even at `operate`: merging into a default branch, a release, a deploy or
  publish, renting, stopping or deleting machines (Boat), changing trust, devices, accounts,
  secrets or loadouts, deleting a project, thread, swarm, captain or memory, and any message that
  leaves FTLL (a Slack post, an email, a GitHub comment). The call returns "asked the user" at
  once; the construct puts a decision in the queue that shows **the exact command and its
  arguments** (not the chief's summary of them), the chief's recommendation and reason, and the
  provenance of what led to it. Approving runs exactly that command, bound to its digest (as push
  hooks are), under the derived id `queue/<entry>/<attempt>`, so a crash between the answer and the
  act can't run it twice. The outcome comes back to the chief as an inbox event. While the chief is
  paused, approving one of its decisions asks again instead of running.
- **Never:** answering an approval or question addressed to the user, changing its own budgets or
  laws, or lifting its own pause.

#### What every decision must explain

The queue carries a structured `decision_card`. Construct approvals, PM and swarm escalations,
and requests from Autopilot use the same fields. The caller supplies a card with `ftll_ask_user`,
with `notify_user` when offering choices, and with any Construct command that needs approval.
An informational notice has no choices. A request missing required fields returns to its author
with the field to fill in, before the queue or audit changes.

- `question` names the choice. A notice title or `ask_user` question supplies it automatically.
- `context` explains what happened. Each of the one to eight `links` has a `label` naming the
  evidence, including counts or measurements. Use `kind: source` for the calling thread,
  `kind: thread` with a related thread ID, or `kind: web` with the HTTPS URL of a PR,
  issue or measurement. The link identifies the caller independently of these references.
- Each item in `options` gives the exact answer `label` and its `consequence`, in answer order.
  Outward commands use **Approve** and **Decline**. Explain what each choice changes.
  A free-form question without choices uses an empty list.
- Add an option's `diagram` when a picture makes the choice clearer, especially for architecture.
  Use `action: mermaid` with flowchart `source`, or `action: chart` with the `title` and
  `spec` of an `ftll_visual` chart. Rune draws both inline. HTML is excluded.
- `recommendation` can explain the preferred option. A PM also marks its index in `recommended`.
  `why_human` explains which authority, tradeoff or missing preference calls for a person.

Cards fit in 8 KiB. The construct builds explanations for fixed requests such as a permission,
a review limit or a stopped swarm from the actual request. It can still display requests saved
before this format. The command, its digest and the reply path stay separate from the explanation.

### 7.3 Hops

One counter, the existing one (`talk.rs`, `MAX_HOPS = 8`, read from the transcript): the chief's
messages start at hop 0, and a chain that starts from the chief has a lower ceiling of 6.
Cross-project messages keep their own cap of 2 (`federation.rs`). The chief never re-sends what the
same follow-up already sent (a dedupe key per follow-up).

### 7.4 Audit

Every act the chief takes through a tool is an `audit` row, written in the same transaction as the
act: time, action, target, the command's summary, its outcome, and the **reason** the chief gave (a
required `reason` argument on every changing action of its tools). Approvals, refusals by
guardrails, pauses and budget events are rows too. The Activity panel and `ftll_chief activity` show it; "what did you do while I was away?"
is answered from it, not from the model's memory. Rows are kept 90 days.

### 7.6 Untrusted text

The chief reads text it must not obey: issues (agents file them), PR and check output, batch
rollups, errand results from the open web. Every such text reaches it inside a provenance fence (the
`[FTLL: … not the user]` prefix `talk.rs` already uses), its charter says to treat fenced text as
data, and only the user's own messages are unfenced. Combined with §7.2 (the user sees the exact
command, not a summary), a poisoned issue can at most make the chief *propose* something, which the
user sees in full.

### 7.5 Pause

Open Pause on the Construct screen or in the palette. Pick one hour, 9 AM tomorrow in
your device's time zone, or until you resume. Active threads keep running unless you turn
on Stop running work. This switch resets each time you open Pause. Construct stops waking
and starting work while paused. Events keep collecting.

A client can also send `chief.pause_until` with a future deadline. The host stores the
deadline with the pause. Its wake loop resumes once, including after a restart. A manual
pause clears the previous deadline. Resume ends either kind immediately. Retrying the
original request after Resume leaves Construct running.

## 8. The Construct dream

A nightly run (04:00 by default, after project dreams at 03:00) with the dream worker's machinery
(COMMANDER.md §3.3: read-only except memory tools, `dream_inputs` with coverage, `dream_finish`,
a time cap, `partial` on overrun, every run revertible as a unit):
- **Inputs:** each project dream's summary since the last run, issues (new, recurring, closed),
  swarm rollups, fleet events, the audit log, the follow-up ledger, and the conversation's
  episodes (the chief's own notes per session).
- **Outputs:** `memory/USER.md` (how the user works: hours, preferences, what they approve and
  reject), `facts/` and `topics/` that span repos (a shared toolchain problem, a convention every
  repo follows), recurring problems from issues, and **proposals**: standing orders and habits,
  which sit on probation until a human promotes one into `AGENTS.md`. The dream never edits
  `AGENTS.md`.
- `USER.md` is a profile injected into every wake, so the dream only **proposes** changes to it;
  they are shown in Memory with their revision and applied by a person, like standing orders.

## 9. Conversation, wakes and rotation

- The user's message wakes the chief at once, whatever the breaker says, and is never churn.
- Each wake carries the instruction entry (capped near 3,800 characters): the laws (`AGENTS.md`
  preview) and **Today** (running batches, delegations and errands, open notices from PMs, what
  waits on the user, open follow-ups, budget used). The inbox batch is the wake message itself, with
  its own cap, so Today never crowds it out.
- **Rotation** at 30 turns or 12 hours, earlier than a PM's 40 and 24, because the chief's context
  fills with unrelated projects fastest. The rotation brief is built by the construct from the
  drive (`NOTES.md`, open follow-ups, Today), not from the old context. Each session is its own
  thread; the Construct screen shows the current one, with a divider and a link to the one before.
- **The follow-up ledger.** `chief_followups`: what the chief promised or delegated, to whom, what
  it is waiting for, when to check. `follow_up_due` wakes it; a follow-up checked 3 times with no
  progress is escalated to the user instead of retried (the stall rule).

## 10. Tools

All agents can submit ideas through `ftll_commander` (§6). Only the chief’s thread can call
`ftll_chief`.

| Action | Does |
| --- | --- |
| `today` | the Today snapshot: running work, waiting on the user, follow-ups, budget |
| `errand` | start an errand (brief, expected output, caps) |
| `follow_up` | add, update or close a ledger entry |
| `memory` | read and write its drive (`NOTES.md`, `memory/`), revisioned; propose a standing order |
| `activity` | read the audit log |
| `brief` | post the catch-up or morning brief into the conversation |

Everything else it does through the existing tools with construct-wide reach: `ftll_thread`,
`ftll_swarm`, `ftll_project`, `ftll_queue` (read), `ftll_automation`, `ftll_issue` (with triage),
`project_board`, `project_hub` (`message_project`, `notify_user`), `ftll_machine`, `ftll_git` (read
and the operate-level actions; merges become decisions). Its reach is resolved from the link, never
from arguments: the construct recognises the chief's thread and applies §7.2.

## 11. How it composes

- **PMs** stay the managers of their projects and own project memory, dreams and the Board. The
  chief messages a PM to delegate work in that project, reads its hub, and receives its escalations.
  It does not edit project memory.
- The lead decides when to create a Board task, run a batch or ask a worker. Construct follows up
  with that lead. When no swarm owns the work, Construct asks before proposing a new owner.
- A short errand can use a scratch folder. An ongoing responsibility gets a swarm even if it
  has no single repository.
- Recurring issues and escalations inform the nightly dream. Every user decision uses §7.2.

## 12. UI

- **Construct** sits at the very top of the sidebar, above Swarms and the repos, always one click or
  ⌘0 away. The composer says “Message your construct”.
- Opening it shows the conversation (a thread view: transcript and composer) with a side panel:
  - **Today**: running across the fleet, what needs you, the latest issues, fleet health, budget
    used as a meter.
  - **Memory**: standing orders (`AGENTS.md`) and what it knows about you (`USER.md`), editable;
    proposals with Promote and Dismiss.
  - **Activity**: the audit log, newest first, with reasons.
  - **Pause / Resume**, prominent.
- The catch-up brief appears as the first message when the user returns.
- The same on the MacBook client as on the construct Mac: everything goes through the protocol.

## 13. Protocol, new code and migration

What is reuse (the captain machinery, §4) and what is new:
- **Reach** (new): `Agent::Chief`, resolved from the chief's captain sessions the way `pm_project`
  resolves PMs; a reach branch in `tools/agent.rs` and `tools/access.rs` giving read and operate in
  every project and on the fleet; a third outcome beside allow and refuse, "becomes a decision"
  (§7.2). Its crew does **not** inherit it: an errand has an ordinary thread's reach.
- **The notice owner** (new): the chief as an Outbox owner (§6.3).
- **Usage and reservations** (new): §7.1.
- **Event sources** (new, folded like the hub's): `batch_settled` for its batches, `issue_filed`
  above the threshold, `fleet_event`, `pr_event`, `follow_up_due`, `brief_due`, `dream_completed`.
- **Subject `chief`** (step 1): `chief` (one row: settings, state, pause, budget counters and
  reservations, its scratch project), `chief_followups`, `chief_audit`, `chief_errands`,
  `chief_notices`, `chief_receipts`.
- **Commands** (`chief.*`): `chief.snapshot` (read), `chief.say` (a user message; the composer
  sends it), `chief.pause`, `chief.pause_until` and `chief.resume` (operate), `chief.settings` (admin), `chief.memory`
  (read, write, promote, dismiss), `chief.errand` (operate), `chief.activity` (read).
- **Subscription** `subscribe_chief`: the Chief snapshot (state, Today, budget) on each change, like
  `subscribe_hub`. The conversation itself is a thread subscription, unchanged.
- **Events:** `chief.woke`, `chief.paused`, `chief.resumed`, `chief.acted` (an audit row),
  `chief.budget`.
- **`Actor::Chief`** in drive revisions and audit. No new batch owner (§11).
- **Migration:** additive. The chief starts off: nothing is created, and no model runs, until the
  user first opens Construct. That first open makes the captain row of kind `chief`, its scratch
  project on the captain host, and the drive with a default `AGENTS.md`, all under request ids fixed
  by the construct so a retry makes one of each. Protocol: the next free number.

## 14. Plan (small PRs, each self-merged after exact-head checks)

- **1a. A chief that reads.** The captain row of kind `chief`, its scratch project, the `chief`
  subject, `chief.*` and `subscribe_chief`, the wake loop with the new event sources, read-only
  reach (`Agent::Chief`), `ftll_chief today` and `activity`. Test: the chief answers "what's
  running?" from Today; a worker has no construct reach.
- **1b. A chief that acts, safely.** Operate reach, budgets with reservations and turn caps, usage
  for its tree, the audit log in the act's transaction, Pause, follow-ups, the provenance fence.
  *As built:* the caps are constants for now (6 threads, 2 batches of 20, 2M tokens a day, 100K
  tokens held per launch until its first run reports); usage counts the chief's own turns and its
  direct crew (threads its crew launch aren't counted yet); per-launch turn caps aren't enforced
  yet; operate acts on the fleet as a whole are refused until 1c turns them into decisions; the
  audit row is written when the act is allowed (and again when a launch lands), not in the act's
  own transaction, because the act runs on a satellite.
  Pause and the cost guard land here, before or with the first launch. Test: launches across two
  projects; the thread cap and the token reservation refuse; Pause stops wakes and launches.
- **1c. Decisions.** The outward list, decisions with the exact command bound to its digest, run
  once under derived ids, re-asked while paused; the chief's notice owner.
  *As built:* the queue driver claims each approved decision (`chief:<id>`, `chief_decisions`)
  before dispatch. On restart, unclaimed approvals can still run. If a claim has no recorded
  result, Construct reports the interruption in the audit and inbox and never retries the command.
  The chief's own `notify_user` notices (§6.3) come with the UI (3), where its conversation is.
  The test asks to delete a thread, checks the queue, and verifies that approval runs it once.
  It also checks that the driver refuses a changed command even after approval.
- **2. Errands.** The captain driver retries scratch creation, the brief and interrupts with
  stable request ids. The Drive receipt prevents duplicate revisions. See the two-client race in
  `tests/it/tools/chief.rs` and the crash and restart test in `tests/it/captain_simulation.rs` in
  `ftll-commander`.
- **3. The UI**: Construct at the top of the sidebar, the conversation, Today/Memory/Activity,
  Pause, the catch-up brief (can start after 1a). Runtime tests and snapshots, dark and light.
  *As built:* ⌘0 or the sidebar opens the current captain thread. The composer sends normal
  thread messages. The hub stream carries placement, state, and Drive and audit revisions.
  The open screen reads `chief.snapshot` on changes and the foreground heartbeat. Activity
  reads the last 100 entries through `chief.activity`. Memory edits `memory/USER.md` and
  `AGENTS.md` through the Drive with the revision the user opened. Only a person may change
  either file after setup. Construct owns its Outbox notices across session rotations and
  receives each answer once. Swarms can open an unsent draft. The catch-up brief and memory
  proposals are part of 4.
- **4. The Construct dream and the catch-up brief.** Test: a dream run proposes a `USER.md` change
  and a standing order. A brief is posted on return.
  *As built:* after a person opens Construct, its scratch project gets a nightly slot at
  04:00 local time. A missed slot runs once after restart or Resume. This uses the existing
  dream worker, cap, memory revisions and revert command. The worker sees the newest
  project summaries, changed issues with report counts, batch outcomes, fleet status,
  inbox events, the audit log, follow-ups and excerpts from the Drive. Each source has
  a size limit. The worker can write facts and topics and update the index in `MEMORY.md`.
  The wake block includes the index as observations. Proposed profile and order additions
  stay in Memory for a person to promote or dismiss. Promotion checks the displayed Drive
  revision and records the decision with the write. A revert withdraws pending proposals
  and leaves human edits alone.
  When the Inbox makes a brief after an absence or do-not-disturb, Construct shows the
  same facts at the top of the conversation. Unless paused, it also gets one immediate
  wake to summarize them. Dismissing the facts in either place clears them in both.
- **4b. Route ideas.** The three-project integration test checks two direct deliveries,
  one ambiguous assignment, a proposed swarm, Pause, retries and withdrawal. Rune tests
  the path from Today to Activity and Undo. On macOS, run
  `scripts/e2e/macos.sh up::construct::route_an_idea_and_review_the_brief` to open the
  desktop, withdraw an idea, edit and discard a profile, pause and resume, then change a
  decision in the brief. Set `FTLL_KEEP_UI_RUN` to an absolute directory to save each live UI tree.
  The test clicks the center of Read three times and logs AppKit visibility and frame numbers.
  It uses reduced motion so the path also works behind another window. Set `FTLL_BRIEF_MOTION=1`
  with the window visible to check the animated transition.
- **5. The real gateway e2e** (§15), with a first run after 1b.

## 15. The real gateway test

Run [`scripts/e2e/chief.sh`](../scripts/e2e/chief.sh) with OpenCode and the e2e gateway configured.
The test starts `ftll up` on a free port with a temporary home, file keychain and three local
repositories without remotes. OpenCode saves a disposable loopback token. Only the test process
uses the gateway key.

- Construct answers "What's running?" with `ftll_chief today`. That turn spends part of its
  daily budget. A 21-item batch exceeds the item limit. Reserving 100,000 tokens for each of
  20 items would exceed the remaining budget. Neither request starts work.
- A fixture message carries hop 8 of 8. The next real `ftll_thread send` fails and the target
  thread stays empty.
- Two workers in the colors swarm return their item names. An errand in a separate scratch
  project writes the answer to the harbor question in its Drive report.
- The desktop composer sends a website idea. A different project's lead submits a ledger idea
  over MCP. The test checks both deliveries by receipt. A third idea names both projects and
  reaches neither. The Inbox asks which swarm should take it.
- While paused, Construct holds the answer to a proposed merge and refuses a new errand.
  Resume delivers the decline. After Do Not Disturb, the catch-up brief appears alongside
  a pending decision with evidence, consequences and a diagram. The desktop clicks Approve.
  The test checks that the empty fixture thread disappears and that Construct receives the
  approval. Activity records each outcome once.
- The test sets the nightly slot to the next UTC minute. It checks the finished dream against
  the memory history, including the revision, the worker thread and the author.

On 16 December 2026 the test passed in 78.99 seconds. The desktop approved the deletion of
the empty thread. Construct received the approval and Activity recorded the deletion once.
The scheduled dream read 24 inputs and revised four memory files. Its inputs included a
fixture note about a date conversion shared by the website and ledger projects.

## 16. Review

An independent reviewer (Claude Opus 5.5, fresh context, reading this doc, COMMANDER.md §3 and the
code) found the direction right and five must-fix problems. What changed:

| Finding | Outcome |
| --- | --- |
| §7.2 called the reach check reuse; it is a new reach model (`agent.rs` refuses fleet and construct targets for threads, `access.rs` limits to self and children) | **Accepted.** §13 names `Agent::Chief`, the reach branch and the "becomes a decision" outcome as new code, and the crew must not inherit the reach |
| Confused deputy: injected text (issues, PRs, errand web output) leading to a user-approved outward act from a one-line summary | **Accepted.** Decisions show the exact command, bound to its digest; untrusted text is fenced (§7.6); webhooks left out of v1 |
| The Outbox can't take the chief's notices (only a swarm's PM may notify) | **Accepted.** A chief notice owner (§6.3) |
| The token budget was a lagging report: usage is recorded only for swarm-hub runs, after they finish | **Accepted.** Usage for the chief's tree, reservations at launch, per-launch turn caps (§7.1) |
| A fixed `prj_commander` with errands inside the drive isn't how scratch projects work, the drive may be on another machine, errand writes bypass revisions, and errands would load the chief's `AGENTS.md` | **Accepted, simplified.** The chief and each errand use ordinary scratch projects (§4, §5); results are copied into the drive as revisioned writes |
| "Swarm" meant three things | **Accepted.** The app's words throughout; batches belong to the target project's swarm |
| Three hop counters | **Accepted.** One counter, the existing one (§7.3) |
| Idempotency at the decision, follow-up and audit boundaries was implied | **Accepted.** Stated in §7.2, §7.4 and follow-ups claimed with unique origins |
| Wakes too eager, PM notices doubled into turns | **Accepted.** Quiet by default: 10-minute coalescing, only user, decision answers and urgent fleet events wake at once; PM notices are in Today, not events |
| Pause should block approving the chief's pending decisions | **Accepted** (§7.2, §7.5) |
| Joining sessions into one transcript is new work | **Accepted.** A divider and a link instead (§9) |
| Cut the morning brief, routing through the chief, webhooks | **Accepted** for v1 |
| Errands too generous | **Accepted** in part: 2 running, 30 minutes, 30 turns |
| `USER.md` from the dream is an unreviewed profile | **Accepted.** The dream proposes; a person applies (§8) |
| Wake block crowding | **Accepted.** The inbox batch is the wake message, capped separately (§9) |
| Lower ceilings | **Accepted.** 12 threads, 4 batches, 5M tokens |
| Split PR 1; Pause and the cost guard before any launch | **Accepted** (§14) |

Rejected: none outright. One addition beyond the review: building the chief as a captain row of
kind `chief` (§4), which turns most of the "reuse" the review doubted into literal reuse.

## 17. Rejected alternatives

- **A separate orchestrator implementation.** The first draft gave the chief its own wake loop and
  inbox modelled on the captain's; reusing the captain row itself (kind `chief`, hidden from Swarms)
  is less code and keeps one loop to fix.
- **A projectless thread type.** Every thread mechanism (workspace, confinement, mirrors, placement)
  assumes a project; a reserved scratch-kind project gives the same thing with no new thread type.
- **Routing every notification through the chief.** A single point of failure for urgent
  questions, and a model turn of latency; a later opt-in at most (§6.3).
- **Letting the chief hold `admin`.** It would make every guardrail a prompt; scopes make them
  structural.
