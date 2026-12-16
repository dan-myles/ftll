# Coordinator decisions on COMMANDER.md and DESIGN.md (2026-12-09)

Both documents are adopted as written, except for the overrides below. All of them can be undone.

## DESIGN.md open questions
1. **Amber on light.** The large fields and buttons keep `signal` amber. Small status marks in light mode use a darker amber, so the mark reaches at least 3:1 on every light ground. Shape, weight and count still go with the colour. Reason: accessibility costs nothing here, and dark mode is unchanged.
2. **Transcript width.** Prose is capped at about 75 characters (roughly 640pt at 15pt Plex Sans). Code blocks, diffs, tool output and tables can run to 720pt. Reason: the user's taste skill sets 45 to 75 characters for running text, and code is the exception.
3. **The `rune-kit` bridge comes first.** Unit D1, the design foundation, builds the `ftll-ui/src/theme/` API and the `rune-kit` restyle bridge, bundles the fonts, and adds the five design tests. It runs in parallel with C1 once the four wave 2 units are merged. Every later UI unit builds on D1. D1 also restyles the screens that are already merged.
4. **Native macOS window corners and traffic lights stay.**

## COMMANDER.md
- Order as in section 7.3, plus D1 alongside C1.
- Git, terminal, palette/keybindings/notifications and settings/accounts run alongside from wave 4. Git can start right after C1, because it doesn't need lanes. The terminal needs C2's lanes.

## Onboarding (user, 2026-12-09: "make sure onboarding is fucking beautiful")
Unit **O1: Onboarding**. Depends on C4b (`ftll up`), P1 (app bundle) and D1 (design foundation). It runs in wave 4 next to C5.
- **First launch:** the app starts its embedded `ftll up` with no prompt.
- **Steps:** the user picks "This Mac runs your construct" or "Connect to a construct…", which takes a pairing link or QR. The app then checks for OpenCode and offers to install or update it, without root. Then providers:
  - the free OpenCode models work right away
  - subscriptions sign in through OpenCode's own flows, and API keys and custom endpoints are pasted
    once; the construct keeps every account and gives it to every machine (BYOK, unit K1,
    [BYOK.md](BYOK.md)). The `claude-agent` configDir approach planned here was never built:
    OpenCode 2.4.6 offers no such option
  - switching accounts is always the user's choice
- **Finishing:** the user adds a first project (folder picker or clone) and lands in a first thread with a real streamed reply, using `opencode/big-pickle` when no provider is set up. Optional last step: add another machine.
- **Design:** it follows DESIGN.md exactly and is the showcase screen. One idea per screen, large type, the full content, keyboard-first, and resumable if quit halfway. Before building, consult Fable 5.2 (claude-fable-5-2) for an onboarding design pass with `/personal-taste` rules and add the result to the unit brief.
- **Evidence:**
  - `--snap` of every step in dark and light
  - Runtime tests for every path, including skip, back and resume
  - a `--realtime --script` run of the real app from a wiped data dir, through all steps, to a streamed `pong` reply
  - the verifier also judges the snapshots against DESIGN.md's checklist

## Design direction v2 (user, 2026-12-09, overrides the flat "watch desk" v1)
"design looks fucking horrible rn, go for vercel like apple glass type of thing, floating, everything animated subtly, always high fps, goregous design please"
- DESIGN.md is being rewritten by Fable 5.2 as v2: Vercel polish plus Apple glass (translucent, blurred, floating panels with continuous corners, layered soft shadows, subtle springs everywhere). v1 moves to DESIGN-v1-flat.md. The v1 decisions on amber light marks, square corners and no-lines are void; the transcript-width rule stays.
- Rune primitives exist: `rune-light` glass with continuous corners, `rune-kit` `backdrop_blur(sigma)`, `Shadow` layers, springs. Any gaps go through a small Rune patch on our pinned rev, or a fallback.
- "always high fps" is a hard gate. D1 must measure a frame-time budget (target 120 Hz, p99 under 8 ms while streaming in a glass layout) and keep zero frames when idle. Blur never sits over streaming content.
- `/personal-taste` rules still apply where they don't conflict: no emoji, eyebrows, index numbers, tiny tracked caps or fake content; few type sizes; plain copy.
- Onboarding is designed in v2 in the same pass (ONBOARDING.md, proto-onboarding/).

## deslop-ui (user, 2026-12-09: "also use deslop ui skill while developing please")
- Installed at `~/.claude/skills/deslop-ui` (from github.com/kmaida/deslop-skills @ b39c7cc). Every UI unit invokes it while building, and runs its review mode on its snapshots before reporting. Verifiers run review mode too and finish with "The AI Slop Test".
- Reconciling it with the glass direction: the user asked for glass, so glass stays. Per deslop's own rule, though, blur and translucency are reserved for surfaces that genuinely float over content: the palette, menus, popovers, dialogs, the composer and toasts over the scrolling transcript, and panels over the canvas. They are not on every surface. Glass must not become "default-dark with glassmorphism everywhere", and it must not be a copy of Apple's design language; it reflects how the construct coordinates the fleet.
- Concrete bans from deslop on top of the taste rules:
  - single-side accent bars
  - decorative pulsing dots (a pulse only for genuinely live running state, used sparingly)
  - uniform big radii on everything (use a radius scale)
  - nested cards
  - glow orbs and blobs
  - decorative ⌘K pills (only real shortcuts)
  - gradient text
  - coloured glow shadows
  - decorative sparklines
  - scroll fade-in on everything
  - transition-all
  - uniform airiness (dense where users work)
  - em dashes in UI copy
  - slop vocabulary
  - inconsistent casing (sentence case)

## Design v2 follow-ups (coordinator, 2026-12-09, after reviewing the proto-v2 snaps)
1. **Native window translucency is ON by default** if D1 measures it within the fps budget, with a setting to turn it off. Reason: the user asked for visible glass, and dark-mode glass over a near-black field reads too quiet without it. If it costs budget, ship it off and say why.
2. **Fleet gets a denser variant.** D1 builds the Fleet home both ways: the current card layout, and a dense single table for machines and captains with decisions on top. Run deslop's AI Slop Test on both and keep the one that passes. The current version partly fails. Reversible.
3. **The blue/cyan focus rectangle drawn around the traffic lights** in every proto-v2 and onboarding snapshot is a bug. Native window controls get no FTLL focus ring.
4. **The onboarding states that have no snapshot yet** are part of O1's evidence: the first-thread composer before send, pairing-link entry, the Claude sign-in return, the API key form, clone progress and the machine-joined confirmation.
5. **The fps budget on a real 120 Hz display**, measured per DESIGN.md §7.4, is a D1 merge gate.

## Free-model rate limit (2026-12-09 ~06:20 UTC)
OpenCode's free tier answers every free model, `big-pickle` included, with `FreeUsageLimitError` (HTTP 429, retryAfter ~18.4 h, so it resets around 2026-12-10 00:45 UTC). No paid provider is configured, and I will not spend the user's Claude subscription or keys on test runs without being asked.
- **Until it resets:** a PR may merge on these four grounds together:
  1. CI is green.
  2. The verifier passed.
  3. Scripted-backend and recorded-fixture tests cover the changed logic.
  4. The real-model e2e passed at an earlier head of the same PR, or the change doesn't touch model-facing behaviour.
  The PR body then says "real e2e pending (free tier limit)".
- **After the reset:** a scheduled one-off run re-runs every real e2e script on main and on every open PR. Any failure is a must-fix, routed to the owning worker or a new fix unit.
- Workers record the 429 behaviour as evidence: runs fail cleanly with the error, and queues and approvals survive.

## OpenCode message ids (2026-12-09)
There is one id path, owned by Composer (PR #5):
- **Minting:** `Backend::new_message_ref()` mints the id. OpenCode overrides it with `composer::ascending_id("msg")`, which produces the same time-ordered format OpenCode itself uses.
- **Sending:** the id travels as `Prompt.id`, and OpenCode dedupes on it.
- **Storage:** the id is stored per item in `message_refs(item, backend)`, inside the transaction that admits the item. `/clear` deletes the thread's refs.

Sidebar (PR #4) adopts this when it rebases:
- Drop the `msg_<item uuid>` scheme and the `send(session, item, text)` signature change.
- Fork points read `message_refs`.
- Fork-copy ids are recorded in `message_refs`, or in a table keyed the same way.

Reason: ascending ids are correct whether or not OpenCode orders by id, so one path serves the outbox, rewind and forks.

## Folder attachments (2026-12-09)
FTLL no longer sends folders as path attachments.
- **Inside the project:** the folder goes into the prompt as a project-relative path reference. The agent reads it with its own tools, under the thread's permission mode.
- **Outside the project:** the folder is refused.

Files are still read by ftlld through the project capability and sent as bytes.

Why: confining a folder at attach time can't hold until OpenCode reads it (the folder can change in between), and the agent can already read files inside the project.

## Forks of older threads (2026-12-09)
A thread whose kept messages have no stored backend message id (anything created before the message-id change) gets `can.fork = false`, with a one-line explanation in the menu. There is no count-based backfill. Reason: guessing fork points is exactly the bug the review found, and only pre-release dev data is affected.

## Spine session actor and watchdog (2026-12-09, after the third spine review)
- **One actor per OpenCode session.** `ftll-opencode` run tracking becomes one task per session that owns all of that session's state: generations and phases, recovery obligations, end suppression and mapper items. It reads every input from a single channel and checks its own state before any network side effect. Reason: three review rounds kept finding races between separately held copies of that state.
- **Executions OpenCode starts itself are first-class.** They get a `RunStarted` event, a persisted run id, and a place in reconciliation. This is owned by the spine; Composer drops its copy.
- **The watchdog is the ftlld binary itself.** It re-execs into a hidden watchdog mode and puts the server in its own group with `process_group(0)`. There is no shell job control, so it works on macOS and Linux (dash). TERM-to-KILL escalation survives the leader exiting, and the supervisor waits for cleanup to finish before it starts a replacement.

## FTLL is the permission policy engine (2026-12-09, after the second approvals review)
OpenCode's permission state can't be kept equal to what FTLL shows. Saved repository grants override session `ask` rules, a child captures its parent's rules before it is published, and child listings are paged. So FTLL stops trying to sync modes into OpenCode, and enforces them itself:
- **Fixed backend rules.** Every OpenCode session FTLL creates, children included, gets a fixed ruleset that asks before every gated action. Those rules never change, so children always inherit "ask".
- **The mode is FTLL state.** Approval-required, auto-accept-edits, auto and full-access exist only in FTLL. Each ask is answered by FTLL under the thread's current mode. Allowed actions get an immediate `once` reply. Everything else becomes a card. A mode change is a local atomic update and takes effect on the next ask.
- **Thread grants are FTLL rules.** "Always allow <pattern> in this thread" is stored and matched by FTLL, using OpenCode's glob semantics, and answered with `once`. OpenCode's `always` reply is never sent.
- **OpenCode runs with an FTLL-owned config and data directory.** No pre-existing repository grants or user-global permission config can loosen the rules. Provider accounts are the construct's (BYOK, [BYOK.md](BYOK.md)), written into each machine's OpenCode through its credential API: free models work immediately.
- **If FTLL is disconnected, the agent waits.** It never runs unchecked. Recovery reads pending asks and answers them by mode.
- **Cost.** One local round trip per gated tool call in full-access mode, a few milliseconds. That is an acceptable price for "what you see is what's enforced".

## Snapshot size (2026-12-09)
- Thread snapshots and events never carry attachment bytes. They carry references (id, name, mime, size). The UI fetches bytes on demand with a bounded `attachment.read`.
- A size refusal is a non-transient error. It is shown for the affected thread or command and never triggers a reconnect loop. Commands are checked for size locally before they are sent.
- Full snapshot paging is deferred to construct unit C2 (lanes).

## Thread title ownership (2026-12-09)
- Each thread carries `title_source` (`auto` or `user`) and a `desired_title`.
- OpenCode auto titles apply only while the source is `auto`.
- Any title FTLL writes makes the source `user`: a rename, an applied Regenerate, or a fork's initial title. After that, backend renames never change the shown title. FTLL re-PATCHes `desired_title` until OpenCode converges.
- Manual unread is cleared only by an explicit viewing transition in that client, never by a passive client that happens to have the thread selected.

## Permission engine hardening (2026-12-09, after the third approvals review)
- **Unguarded tools are disabled.** Any OpenCode tool that changes state without raising a permission request is turned off in FTLL's isolated OpenCode config. That starts with OpenCode's own worktree-creation tool, because FTLL's Git unit owns worktrees. The approvals unit keeps an audited list of OpenCode 2.4.6 tools with their permission coverage, and a test fails if a new unguarded tool appears.
- **Project trust.** If FTLL cannot switch off OpenCode's project and ancestor config discovery, a project whose config loads plugins (or anything else that can change permission results) is "untrusted" until the user explicitly trusts it, the way workspace trust works in editors. FTLL won't start agent sessions in an untrusted project. The card says why in one or two plain sentences, offers Trust this project, and the decision is stored per project. Projects with no such config are trusted silently.
- **The matcher copies OpenCode's pinned semantics exactly.** It matches UTF-16 code units, and path case sensitivity follows the platform as OpenCode treats it. When unsure, it is stricter, never broader.

## Deterministic simulation testing (2026-12-09, after the fifth spine review)
- **What it is:** the session task and the daemon run lifecycle get a seeded, deterministic simulation. A fake OpenCode drops streams, delays and reorders responses, starts executions on its own and restarts the server. It runs under a paused Tokio clock, and the run lifecycle's invariants are checked after every step.
- **Seeds and replay:** CI runs a fixed set of 2,000 seeds. A failure prints its seed so it can be replayed exactly.
- **Merge gate:** passing the simulation is the spine's merge gate. Every later unit that adds state to a session (approvals, the composer queue, shell readers, captains) extends the simulation's model and its invariants.
- **Why:** five review rounds each found new race orderings by hand. Simulation finds them systematically.
- **Also:** ftlld and its watchdog stop cleanly on Ctrl-C. The watchdog lives in its own session, so a terminal signal never orphans OpenCode.

## Unclaimed subagent work (2026-12-09)
- Child-session events whose route isn't known yet are never dropped. They are buffered per child, with a bound and a counted overflow note.
- The buffer moves to the root, in order, once the child is adopted.
- If no card claims the child within a timeout, its work appears under the root as an "unclaimed subagent" card.
- Recovery caps at 64 nested children, and the transcript says so when the cap is hit.

## Messages waiting on the agent's own work (2026-12-09)
- A message meant to start a run that meets a run OpenCode started on its own goes back to the head of the visible queue. It keeps its outbox row, id and provenance, and shows the note "Waiting for the agent to finish its own work". Users can Send now, Edit or Remove it.
- A message that may have been accepted before a restart keeps "Delivery unconfirmed". It never becomes Refused.

## Project instructions under config isolation (2026-12-09)
- OpenCode 2.4.6 ties instruction discovery to the same switch that disables project config.
- FTLL finds AGENTS.md, or CLAUDE.md where there is no AGENTS.md, the way OpenCode does. It attaches them through the session instruction channel at session start, at first prompt after a daemon start, and for each subagent, and re-reads them before each prompt.
- Project plugins and config stay off.

## Project config: native by default, gated only where it can loosen enforcement (2026-12-09, supersedes "Project instructions under config isolation")
Turning off project config and injecting instructions brought races: subagents start without instructions, there are entry size limits, and instruction discovery drifts from OpenCode's. So:
- **Default: project config stays on.** OpenCode discovers AGENTS.md/CLAUDE.md, project skills, commands, agents and MCP natively, subagents included. User-global config stays isolated, because FTLL still sets the XDG homes.
- **FTLL's guarantees must hold against project config.** All denies and the `* ask` rule live at session level, which beats project and agent rules. The approvals unit proves, with a live test, that project config can't re-enable a denied tool or loosen a mode.
- **Plugins are the only gated item.** If the repo or an ancestor config loads plugins, the project is "untrusted" until the user chooses:
  - **Trust this project.** Plugins run, and the card says plainly that plugins can change what the agent may do without asking.
  - **Run without project config.** FTLL turns off project config for that project and attaches AGENTS.md/CLAUDE.md itself (the current injection path, kept only for this case).
  Projects with no plugins just work, with no prompt.
- **Matcher.** Case folding of non-ASCII characters is strict: exact match only. Unicode can never broaden a grant.

## Subagent recovery: correct before clever (2026-12-09)
- When work moves from a stand-in card to the real card, FTLL transfers the items' current state. It never replays the raw events again.
- A reused child's history is split into per-call rounds only when the prompt boundaries are actually present. If they aren't, the recovered work stays under one card for that child session, with a note.
- Holding unclaimed child events has three limits: a global byte cap, a per-event cap, and a limit on concurrent parent lookups. Lookups retry on their own timers. After repeated failures, the session is treated as its own root.

## Subagent attribution from OpenCode's own records (2026-12-09, supersedes the prompt-matching rule)
- **Which child a call used.** It comes only from the call's tool part `metadata.sessionID`, never from title or prompt text.
- **Rounds of a reused child.** Map them by order:
  - The k-th user message in the child session (OpenCode seq order) belongs to the k-th parent call naming that child (parent seq order).
  - Extra calls with no round yet are pending.
  - No prompt-text matching at all.
- **Live state beats stale reads.** Recovery reads are versioned against every live claim and content change. A stale read never replaces newer live content, and the obligation is kept and refetched.
- **Unknown ancestry.**
  - A network failure keeps retrying at a slow, bounded interval while the work stays held. Memory is bounded globally.
  - A 404 means the session is gone and can't belong to a live thread. Its held work is dropped, with a counted log line.
  - FTLL's isolated OpenCode runs only FTLL sessions, so this is rare.
- **One held-byte budget.** There is one global 32 MiB budget across the pump and every root. When something must go, evict from the largest consumer first.
- **Closed items keep their real outcome.** A failed command stays Failed.

## Project trust is a choice the user makes, not something FTLL detects (2026-12-09, supersedes "only plugins are gated")
A project's OpenCode config can run code in many ways: plugins, MCP server commands, formatter and LSP commands, provider imports, live reloads, substitutions. Detecting each one is fragile. Running a repo's config is like opening a folder in an editor with workspace trust.
- **When FTLL asks.** If the project, or a folder above it up to the project boundary, has any OpenCode config at all (opencode.json/jsonc, or a .opencode/ directory), FTLL asks once per project before the first thread:
  - **Trust this folder.** Project config runs natively, including later edits to it. The card says plainly that it can run plugins, MCP servers and formatter commands.
  - **Run without project config.** Project config stays off completely, on the restricted server, and FTLL attaches AGENTS.md/CLAUDE.md itself.
- **When it doesn't ask.** A project with no OpenCode config, only AGENTS.md/CLAUDE.md or nothing, starts natively with no prompt. Instruction files on their own don't count as config.
- **Scope of the guarantee.** FTLL's permission modes govern the agent's tool actions. Config the user trusted is outside that guarantee, and the card says so. FTLL never claims more than it enforces.
- **Changing the choice.** Settings can change it per project. A change applies to new threads.

## Spine merge plan and unit S2 (2026-12-09)
- **Merge gate.** The spine merges once the review of 1b34ac0 passes, the four failing seeds are fixed as named scenarios, at least 20,000 local seeds are clean, and a short delta review of the seed fixes passes. CI runs 2,000 seeds. A 50,000-seed test is kept as an ignored test.
- **Unit S2: exact replay from OpenCode's per-session log.** After the wave 2 merges and before C1, the spine moves recovery from inference to OpenCode's per-session durable log (`/api/experimental/session/{id}/log?after=`). It sits behind a capability flag, with the current read-back as the fallback. The simulation models the log. Reason: OpenCode's lifecycle events carry no ids, so ownership is inferred today. A durable seq removes that inference.

## Reused-subagent recovery: one shared card (2026-12-09, supersedes the order-mapping rule)
- **Why the order rule is wrong.** The reviewer showed from OpenCode 2.4.6's source that "the k-th child prompt belongs to the k-th call" doesn't hold. A rejected or interrupted preparation leaves no prompt, a cancellation after admission can keep one, and parallel calls can admit in reverse order. OpenCode exposes nothing that links a child prompt to its parent call exactly.
- **Live attribution stays per call.** Attribution while the stream is live is exact and stays per call.
- **Recovery for a child named by one call** goes under that call's card.
- **Recovery for a child named by more than one call** isn't split. All of that child's recovered work goes under one card, "Recovered work from a subagent used more than once", and nothing is guessed.
- **Exact recovery attribution moves to unit S2**, OpenCode's per-session durable log. If it isn't possible there either, the shared card stays.
- **Scope.** The transcript unit merges once its remaining correctness findings are fixed under this rule. Further subagent recovery refinement belongs to S2, not to this PR.

## Wave 2 integration plan (2026-12-09)
- All four wave 2 branches rebase onto the spine's latest head now, adopt its session API (run ids, per-run read-backs, the Api trait) and extend its deterministic simulation with their own state and invariants:
  - approvals: asks, modes, cards
  - composer: queue, Start/Steer, outbox, joined replay
  - transcript: subagents, routes, held work, readers
  - sidebar: title ownership
- Each runs 2,000 seeds in CI and at least 20,000 locally before its review. Reason: rebasing after each merge and then reviewing twice doubles the cost, and the simulation is the shared merge gate.

## A run is an OpenCode session busy period (2026-12-09, after the 7th spine review; brings S2 into the spine)
OpenCode's interrupt applies to the whole session and can't target one execution. Its lifecycle events carry no ids, and stale interrupts apply to whatever is running. Pinning each FTLL run to one specific execution can therefore only be inferred, and seven review rounds plus the simulation show that inference doesn't converge. So FTLL models what OpenCode actually does:
- **What a run is.** A run is one busy period of the thread's OpenCode session: from idle to busy, until idle again. It covers every execution in that period, FTLL's prompt plus anything OpenCode starts while it's busy (steers, background wakes). Work OpenCode starts while the session is idle opens a new run.
- **Stop.** Stop means "stop the agent in this thread": it interrupts the session's current busy period. A Stop that arrives when the session is idle does nothing. No prompt is dispatched while an interrupt is outstanding, or until the session is confirmed idle afterwards. There's no timeout release; if it can't be confirmed, the session is marked unknown and re-checked.
- **Busy and idle come from OpenCode.** Busy and idle are taken from OpenCode's authoritative session status, ordered and replayed through OpenCode's durable per-session log (`/api/experimental/session/{id}/log?after=`) with a persisted cursor. Unit S2 is pulled into the spine. The OpenCode version is strictly pinned to 2.4.6: refuse anything else.
- **Items.** Items belong to the busy period in which they appear. Permission asks belong to the session's current period, or open a new one.
- **The simulation's fake must match real OpenCode:**
  - interrupts are session-wide and apply to whatever is running
  - lifecycle events are contentless
  - status comes through the log
- **Consequences for the other units:**
  - Composer: a send meeting a busy session either steers or queues, as it does now.
  - Approvals: asks attach to the current period.
  - Transcript: subagent work belongs to the parent's period.

## Busy-period model on what OpenCode 2.4.6 actually provides (2026-12-09, refines the previous section)
The spine worker checked the source:
- On stock `opencode serve` the durable log holds no events. Bus persist is off, so `/session/{id}/log` returns only `log.synced` with the current seq. Live `/api/event` still carries `durable.seq`.
- A prompt to a busy session is steered in. The only 409 is a reused prompt id.

So:
- **Live periods.** `execution.started` opens a period and the terminal closes it. An ask while idle opens one.
- **Prompts and Busy.** A Send carries a client-supplied prompt id. `session.inbox.delivered {inboxID}` names the period that took it. FTLL refuses a Send itself (Busy) while a period shows open. 409 means "already sent with this id", which counts as accepted.
- **Recovery** has no log replay. It takes a snapshot bracketed by seq: read `log.synced` seq, then status, messages and pending asks, then seq again, retrying with a cap and backoff until both seqs match. It splits periods by the idle markers.
- **The cursor** is (seq, last message id) per session, kept in memory.
- **Version pin.** Exactly 2.4.6.

## D1 split (2026-12-09)
- **D1 (started now, base origin/main)** builds the design system in a new crate, `native/crates/ftll-design`. It contains:
  - tokens, glass materials, motion and fonts
  - the rune-kit bridge and native window vibrancy
  - a gallery binary with every component state and the reference screens
  - the six automated design tests
  - the performance proof
  It doesn't touch `native/crates/ftll-ui`, so it can't collide with the open wave 2 PRs. It uses capacity that would otherwise sit idle while the spine is rebuilt.
- **D1b (after wave 2 merges)** restyles every merged screen onto `ftll-design` and points the token-only source lint at `ftll-ui`.

## Spine merge gate: normal operation must be right, failure recovery gets a dedicated unit (2026-12-09, after the 8th spine review)
- **Why.** The spine has been through 8 review rounds. Each round now finds deeper failure-recovery edge cases, and four finished units wait on it.
- **Gate.** The spine merges when the next review finds no must-fix in normal operation: sending, steering, queueing, Stop with no faults, permission asks, titles and subagents, all with the stream healthy and the server alive. That review also re-runs the simulation, which must pass.
- **Fault paths.** Must-fix findings on fault paths (stream loss, server death, request timeouts, daemon restart, inbox withdrawal failure) become tracked GitHub issues. Unit **S2, recovery hardening**, fixes them. S2 runs right after the merge, in parallel with C1, and must land before C2 (machine links) starts, because multi-machine multiplies these faults.
- **Fake fidelity is always must-fix.** The simulation is the safety net, so the fake must match OpenCode 2.4.6 on every point the reviewer found:
  - durable inbox entries survive
  - the settlement window exists
  - timed-out requests can still land later

## D1 merge gate: native 120 Hz proof (2026-12-09, adjusts "Design v2 follow-ups" #5)
- **Why.** Agent sessions on this Mac have no window server ("no one is logged in"), and the attached display runs at 60 Hz, so the native GPU/present proof can't run here.
- **Merge gate.** D1 merges on its independent review plus the measured headless CPU budget (glass p99 1.17 ms, palette p99 1.74 ms, zero idle frames).
- **Native proof.** `scripts/perf-native.sh` is the native 120 Hz proof. The user can run it on a logged-in 120 Hz Mac. D1b runs it whenever a window server is available. Any budget miss becomes a must-fix for D1b.
- **Translucency.** Window translucency stays off until that native run prices it.
- **Merge order.** D1 (#7) is independent of the spine (new crate, base main), so it can merge to main before the spine.

## CI when GitHub's macOS runners are unavailable (2026-12-09)
GitHub's hosted macOS arm64 runners repeatedly fail to start jobs ("not acquired by Runner of type hosted").
- **Fallback gate.** If the `check` job is cancelled without running after 3 attempts, the independent verifier's local run of the same commands (fmt, lint, workspace tests, plus the release simulation) at the exact head SHA, on this Mac, counts as the CI gate for that merge. The merge note says so.
- **Linux job.** A small PR adds a hosted Linux job (ubuntu-latest) to `.github/workflows/ci.yml`. It runs fmt, lint and the workspace tests that need no GPU or window server; GPU/snapshot tests are skipped there unless a software adapter works. It gives some hosted signal whatever the macOS capacity. The D1 worker owns it.
- **The macOS job stays.** When it runs, it must pass.

## Session tasks stay alive while anything is outstanding (2026-12-09)
Two reviews (transcript and approvals) independently found that idle eviction (5 min) drops a session task while a background child is still running or a request card is still waiting. The task's later events then lose their state. The spine adds one general rule: a session task is never evicted while it has an outstanding obligation. Units register obligations through one hook: open children, watched requests, open cards and pending reads. Eviction only drops tasks with none. This is normal operation (a subagent waiting on the user for over 5 minutes), so it's must-fix in the spine round, not S2.

## Machine load (2026-12-09)
- **The problem.** Load stayed around 41 on 18 cores. Two release 50k-seed simulations each used every core, while several cargo builds ran at once. Memory was fine (93% free, no swap). Disk was the real cost: ~450 GB of build caches across worker worktrees, 37 reviewer checkouts and /tmp review copies.
- **Cleanup done.** The coordinator deleted `target/` in finished reviewer checkouts and /tmp review copies, freeing 261 GB.
- **New rules.**
  - Workers build with `CARGO_BUILD_JOBS=6`. Long simulations run with at most 6 threads, once at the end.
  - Every reviewer brief ends with "delete your checkout's `target/` when done".
  - The coordinator clears finished reviewer build caches at each hourly check-in.

## Blur ownership by mount state (2026-12-09, D1 round 4)
- There is one blur slot for transient surfaces. A transient takes it when admitted if it's free, and keeps it until Rune actually removes it, including its exit animation.
- Others admitted while the slot is held draw solid for their whole life.
- Docked→overlay on resize counts as a new admission. With equal-time admissions, the first one processed wins.
- Reason: time-based ownership kept producing clock and timestamp edge cases.
- CI runs the release streaming budget test: required on macOS, with a stated budget on Linux.

## Design v3: dither and cyberpunk over Vercel cleanliness (2026-12-09)
- **Why.** The user on v2 glass: "still bad, getting better but still bad, focus more on dither, cyberpunk aesthethic that is tastefully mixed in with vercel like aesthetic, use FTLL not studio construct". Their reference is trysynara.com; screens are in /tmp/ftll-arch/ref-synara/.
- **Direction.** Clean, dense, crisp base (warm near-black and paper grounds, tight Inter display, Geist Mono labels, hairlines). Dither and cyberpunk motifs are accent and texture, never noise. Glass stays only on surfaces that truly float.
- **Brand.** "FTLL" names the app everywhere. A machine name never sits in the brand slot.
- **Who.** The user said: "dont use fable for design nymore opus 5.5 high is enough". Design work now goes to claude-opus-5-5 at effort high. The v3 designer brief is /tmp/ftll-arch/DESIGN-v3-brief.md. Output goes to /tmp/ftll-arch/DESIGN-v3.md and the Rune prototype /tmp/ftll-arch/proto-v3/. Onboarding is redone in v3 too.
- **D1 (#7).** It finishes its current round on v2 values and merges on its gate. Its infrastructure is kept: tokens plumbing, audits, gallery, meter, modal focus, blur engine. All visual values must live in the token and material module. **D1b** moves tokens and materials to v3, then restyles every merged screen. O1 (onboarding) builds on v3.

## Spine round 8 deviations accepted (2026-12-09)
- Standalone permission asks are cards in no run. Attaching them to the current period closed the card at period end while OpenCode still waited (58 seeds). This matches Approvals.
- A lost interrupt answer on a live server holds the session's prompts until that server is gone. A read can't prove a received interrupt won't still land. It needs a transport failure to happen at all. Settling it without a restart is S2.

## Wave-2 PRs rebase onto the frozen spine head before review (2026-12-09)
- The spine is frozen at 8b7df13 while its round-9 verifier runs. A wave-2 PR that reports ready while still on an older spine base is first rebased onto 8b7df13, then re-checked, then reviewed once. The rebase adopts the spine's shared fixes: R3 prompt ids, same-batch folding, and the `oblige` hook for obligations.
- **Why.** Reviewing on the old base and then rebasing means paying for a second review of the conflict resolution. After the squash merge, `git rebase --onto origin/main 8b7df13` is mechanical.
- Transcript (#6) accepts two documented simulation limits. In both, OpenCode's records can't tell the calls apart: two calls naming the same child, and a call whose events a server exit took. The verifier checks that neither shows up in normal operation.

## No independent PR reviews, remote CI disabled (2026-12-09, user)
- **The user's words:** "dont need PR adversial reviews anymore, just get work done correctly once, make sure local checks are fine, remote CI should be disabled, dont need that rn either! just taking away things so u can ship faster".
- **Done.**
  - The GitHub workflow `CI` is disabled with `gh workflow disable CI`. The workflow file stays, so turning it back on is one command.
  - The running CI jobs were cancelled.
  - The spine round-9 verifier was cancelled.
- **New merge gate.** `cargo fmt --all --check`, `cargo lint` and `cargo test --workspace` pass locally at the exact PR head. Where a unit touches session state, the release simulation at 50,000 seeds also passes. The worker runs these and reports. Whenever cheap, the coordinator re-runs fmt, lint and tests in the worker's worktree at that head before squash-merging.
- **Still in force.** The correctness checklist, the simulation and the e2e scripts. Workers carry the bar themselves now, with no second pass.
- **Superseded.** The "CI fallback" and "D1 merge gate: independent review" parts of earlier decisions. The S2 unit and the fault-path backlog stay.

## Design v3 adopted (2026-12-09)
- **Review.** The coordinator compared the v3 prototype snapshots with the Synara reference (fleet, thread, empty state, onboarding hero; dark and light). v3 reads clean and Vercel-like, with a distinct pixel and dither layer, so it is adopted. DESIGN-v3.md is now the visual spec, and v2's infrastructure rules still apply.
- **Key choices.**
  - Two registers: a flat UI plus a pixel layer.
  - Phosphor amber means only "waiting on you".
  - The dither is a WGSL shader in a Rune effect slot, about 0.09 ms CPU per frame, with zero frames at rest.
  - Glass is used only on the palette.
  - The brand is the FTLL pixel mark.
- **Follow-ups given to D1b-1.**
  - More dither presence: one tasteful static placement per main screen, never behind text. The user asked to "focus more on dither".
  - Sidebar brand alignment.
  - Rounded-corner clipping for dither.
  - Corner ticks that move between targets.
  - The motions not yet drawn.
- **Split.** D1b-1 (now, base main) moves `native/crates/ftll-design` to v3. D1b-2 (after wave-2 merges and D1b-1) restyles every `ftll-ui` screen onto it.

## C2a `ftll-link` merged (2026-12-09, cf4fbe4)
Accepted the worker's choices:
- **Lanes share the link's stream** rather than opening a second connection. SSH stdio has only one stream. Control frames are written first, each lane gets credit-based flow control, and the window is 1 MB.
- **Known limit:** on a slow WAN, a control frame can wait about 100 ms behind lane traffic. A later fix, if needed, is a per-link budget on lane bytes in flight.
- **Framing has its own version**, `FTLL-LINK/1`, and PROTOCOL_VERSION is unchanged.
- **Payloads stay as opaque JSON bytes.**
- **A peer that floods the link is disconnected** rather than stalled. The queue limit is 64 MB.
- **Max frame size** defaults to 16 MB and is negotiated in Hello/Welcome.
- **There is no LANE_STOP frame:** dropping a lane sends a reset instead.
- **C2b** wires `ftll-client` and the satellite onto the link (after C1) and updates ARCHITECTURE.md.

## C1 starts before wave 2 finishes (2026-12-09)
- **What.** C1 (the role split) launched while #3, #5 and #6 are still rebasing. Load was 9 and four workers were active.
- **Why.**
  - C1 does its move in a rename-only commit, so late branches rebase over it mechanically (COMMANDER §5.2 step 5).
  - Waiting for three stragglers would idle the machine for hours.
- **Order.** C1 rebases onto whatever has landed before it reports.
- **S2 stays queued until C1 lands.** It edits the same spine session code that the wave-2 rebases and the move touch.

## Composer simulation ruling (2026-12-09)
- **The situation.** After rebasing onto the spine's final world, where the inbox survives server death, 55 of 2,000 composer seeds failed. They are long-tail races around Stop, server death and replays.
- **Must fix.** Any failure in a history with no fault, plus the liveness case: prompts OpenCode holds with nothing to run them.
- **May defer to S2.** The run-outcome label (failed, interrupted or completed) for runs touched by a server death or daemon restart. For those runs only, the oracle is relaxed to "some terminal outcome, and the transcript stays consistent". Each case gets a pinned seed in S2-BACKLOG.
- **Time-box.** About 2 hours, then report the remainder for a ruling.

## N1 iroh transport (2026-12-09)
- **Relay TLS.** The construct's relay uses HTTPS with a self-signed certificate around the construct's own Ed25519 key. Devices check the handshake signature against the key they dialed, through iroh's `custom_server_cert_verifier`; any other relay (n0's, the user's own) is checked against public roots. Reasons: one key pins both the endpoint and its relay, no domain, ACME or CA is needed, and QUIC address discovery, which needs TLS, works. ACME for a user's domain and plain HTTP on a LAN were not needed.
- **The relay carries only the construct's devices.** It admits the construct, paired or pending device keys, and devices presenting an open pairing code's hash. An open relay on a VPS could otherwise be borrowed.
- **iroh runs beside TCP.** The TCP listener stays for this machine's apps (local token) and for devices that paired over TCP and TLS. `--transport tcp` makes pairing links TCP again.
- **A fresh device key per pairing.** A revoked key stays refused, and pairing again means a new key.
- **Lane window on a local network.** Over QUIC, a lane on a path with a round trip under 5 ms grants 256 KB instead of 1 MB. Measured on this Mac: same throughput (about 150 MB/s on loopback) with chat p99 at about 2.5 ms instead of about 8 ms. Elsewhere it stays 1 MB, so long paths keep their throughput.
- **Known limit.** Under heavy machine load (load average about 24), the 100 MB direct-iroh p99 varies from 2.4 ms to 20 ms between runs. TCP's p99 on loopback stays near 0.1 ms. QUIC in user space has more scheduling hops.
- **No protocol bump.** Every protocol change is additive and optional: `machine.network`, `machine.reach`, `Machine.route`, `Device.endpoint` and `device.pair`'s `transport`. Older peers answer the new requests with an error, which callers tolerate.

## Relay mode auto (user, 2026-12-09)
The user said: "yeah go with auto as default". This replaces the brief's default of `commander`.
- **`--relay auto` (the default).**
  - The construct's own relay only, with no n0 relay and no n0 DNS, when other machines can reach the construct: a public address, a VPS, or a shared (100.64.0.0/10) address. Loopback counts too.
  - n0's public relays and DNS/pkarr when they can't, which means a private LAN address behind NAT. iroh then hole-punches to direct paths.
  - Same-LAN peers always go direct through mDNS.
  - Re-checked every 30 s. A change rebinds the endpoint on the same key and port and is logged; links reconnect and resume.
  - A port-forwarded LAN construct can't be told apart from inside, so it should pass `--relay commander`.
- **The other modes stay flags.** `--relay commander` never touches n0; `--relay n0`; `--relay <url>`; `--relay off` for the LAN only.
- **Visibility.** `ftll doctor` and `ftll machines` show each link as direct, LAN, relayed through the construct, or relayed through n0. When a link has sat on n0's relay for a minute, doctor says: "this link is going through n0's free relay because a direct path couldn't be made; terminals and large transfers may be slow". It also suggests opening a port on the construct or pointing `--relay <url>` at your own relay.
- **Evidence.**
  - Tests use a local `iroh-relay` standing in for n0 (`FTLL_N0_RELAY`), so they never touch the internet. With the construct unreachable, setup goes through the stand-in and ends up direct.
  - With the construct reachable, the endpoint has only its own relay and no address lookup, and no DNS query is sent.
  - A lane forced through a relay arrives intact.

## Issues agents file (I1, 2026-12-15)
- **Wire name.** `issue.*` was already N3's GitHub issues, so the people's commands are `feedback.*`. The agent tool stays `ftll_issue`, as the brief names it; its description says it's FTLL's own list, not GitHub's.
- **Context from the satellite.** The git revision exists only on the satellite, so the satellite reads the checkout when it forwards an `ftll_issue` call (`ToolCall::checkout`, beside `upload`). Arguments can't set it.
- **Dedup by title words.** A report joins an open issue when their titles share at least 60% of their words. That's simple, deterministic and explainable; nothing semantic.
- **Fail closed on a shut vault.** If K2's store holds references but won't answer, a report is refused rather than stored without its known-values scrub.
- **Merged duplicates leave the lists.** They are closed and carry `merged_into`; their number still opens them.
- **Triage by a swarm is opt-in.** The swarm setting `triage_issues` (off when left out) lets a PM or captain triage and merge through `ftll_issue`; workers never can, and people always can.
- **One Board task per issue,** on the project that hit it first, made under a request id derived from the issue so a resend can't make two.
- **The Issues screen's rail glyph is a flag** (`icon::FLAG`, added to ftll-design), not a filter.

## Repos, not folders (G1, 2026-12-15)

The user: "we dont really want project folders we really want some way to just do git repos so that
we cn clone them to every machine ... use the constructs git authentication ... github ratelimits are
a bit rough". Adopted as [REPOS.md](REPOS.md) sets out. Choices the brief left open, all reversible:
- **Bundles over the blob lane, not a partial clone.** A blobless clone needs its promisor remote
  reachable for every later missing blob; a satellite's only remote would be the construct over the
  link. Bundles are already proven by builds and thread transfer, and leave a complete, offline-ready
  copy. The host is never asked for them.
- **Explicit refspecs for the mirror, not `--mirror`**, which on GitHub also fetches every
  `refs/pull/*`.
- **Freshness window of 30 s and at most two fetches at once** across repositories: one fetch per
  burst of threads, serial requests per GitHub's guidance.
- **Token order for the API client:** FTLL's secret `github.token`, then `gh auth token` on the
  construct, then unauthenticated with a warning.
- **Repo-only (the user, 2026-12-15).** "the ONLY way to add a project is a git repo for now":
  projects are added only as repositories, by address. A folder from before that isn't one shows
  "Not a git repo" (make it one, or remove it) and takes no new thread until then. A repository
  with no remote counts, and stays on its machine. The one-time look marks only projects from
  before; the old `placement.project_add` stays on the wire for the construct's own copies and
  for tests, and no person or agent is offered it.
- **Scratch projects** are the Construct's (C1, agreed 2026-12-15): exempt from repo-only, made
  only by the construct, hidden from repos and pickers.

