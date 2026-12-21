# Proposals

Changes the sentinel found but did not make: they change behaviour, touch an area another unit is
working in, or are too big for a cleanup pull request. Each has a status; the coordinator decides.

## P1. Say the invariant, not which review found it (done, 2026-12-21)

**What.** 35 doc comments open with "Regression (review of #5)", "Third review of #5" and the like,
and about 200 comments carry a unit code (`// S4:`, `/// F3:`). Since the cutover, `#5` points at a
pull request in the private archive, so a public reader can't follow it, and the unit codes mean
nothing outside the wave.

**Proposal.** Rewrite the 35 "review of #N" comments to state what they protect ("A file is read
no further than the total limit allows"), and drop the `#N`. Keep unit codes only where common.md
asks for them (the marker on a unit's block in a shared enum), and remove the rest as each file
next comes up in the rotation. Then add a CI grep that fails on `#[0-9]` inside a Rust comment.

**Decision.** Accepted. Rewrite the `#N` comments file by file in small pull requests, skipping any
file an open pull request touches, then add the guard. Unit codes stay only on shared-enum block
markers.

**Unit codes, 2026-12-21.** The file-by-file removal never happened, so it went in one pass: 260
doc-comment lines lost their code, and check 10 fails on a new one. About 300 plain `//` lines keep
theirs; most are the shared-enum block markers this decision kept.

## P2. Two runtime strings still say `ftlld` (decided, 2026-12-15)

- `ftll-opencode/src/watchdog.rs`: when `current_exe()` fails, the watchdog falls back to running
  `ftlld`, a binary that no longer exists. `ftll` is right. A one-word behaviour change.
- The satellite and the client write the reason `"ftlld restarted"` into the log, and the
  simulation compares against it. Renaming it changes stored data, so it needs either a reader that
  accepts both or a decision to leave old rows as they are.

**Decision.** The watchdog fallback went to U7, which owns the satellite update path. The
`"ftlld restarted"` reason is event-log data, not slop: it stays, and the sentinel doesn't flag it.

## P3. Split `impl Session` in `ftll-opencode/src/session.rs` by subject (deferred, 2026-12-15)

**What.** `session.rs` is 5,166 lines, and one `impl Session` block runs from line 1,292 to 4,940.
It holds prompts, steering, recovery and quarantine, child sessions and budgets.

**Proposal.** Keep `Session` and its fields where they are, and move each subject's methods to a
child module with its own `impl Session` block: `session/prompt.rs`, `session/recovery.rs`,
`session/children.rs`, `session/steer.rs`. Child modules can see the parent's private fields, so
nothing becomes `pub`, and the move doesn't change behaviour. One pull request per subject, at a time
no other unit has `ftll-opencode` open.

**Decision.** Not now. Revisit when no unit has `ftll-opencode` open.

Other outliers for later rounds: `ftll-opencode/src/mapper.rs` (2,855 lines),
`ftll-commander/src/hub/board/mod.rs` (2,340), `ftll-satellite/src/orchestrator/composer.rs` (1,942),
`ftll-ui/src/onboarding/view.rs` (1,959).

## P4. Em dashes in prose docs and one CLI line (done, 2026-12-15)

STYLE.md bans em dashes. `docs/COMMANDER.md` had 31 lines of prose with one, and DECISIONS.md 1.
Table cells that hold only `—` to mean "none" are fine. `ftll loadout` prints its header line with an
em dash (`native/apps/cli/src/loadout.rs`). That is CLI output a script might parse.

**Decision.** Prose only. The prose dashes in COMMANDER.md and DECISIONS.md are gone, and
`scripts/slop-check.sh` (CI job `slop`) keeps them out of Markdown and Rust strings. `ftll loadout`'s
output line is a known exception, written into the script.

## Clippy pedantic leads (accepted, 2026-12-15)

Identical match arms, redundant closures, and arguments passed by value but never consumed: fix them
in small behaviour-preserving pull requests over future runs. Pedantic stays out of CI.

## P5. One blob store for the commander and the satellite (step 1 done, 2026-12-16)

**What.** `ftll-commander/src/blobs.rs` (287 lines) says it works "as on a satellite", and jscpd
finds about 190 of its lines in `ftll-satellite/src/server/blobs.rs` (301): the lane protocol for
`blob.get` and `blob.put`, hashing to a temporary file, and the size and SHA-256 check before the
move. It is the code that keeps a path from a link off the filesystem, so a fix to one copy that
misses the other is a security bug.

**Proposal.** A crate of its own, `ftll-blobs` (one subject per crate), holding the content-addressed
store and its lane handlers, used by both roles. Both already depend on `ftll-link` and `ftll-store`,
and neither gains a dependency on the other. Move the satellite's copy first, then point the
commander at it. Each step is behaviour-preserving.

**Why not done.** A new crate, and code on the trust boundary: it wants the coordinator's yes and a
window when neither role's blob code is being changed.

**Decision.** Yes, as its own crate `ftll-blobs`: the satellite first, then the commander, each step
behaviour-preserving and merged on its own. It starts after v0.1.0 is tagged, because
`Updater::apply` fetches through blobs. A test that fails if a path from a link reaches the
filesystem goes with it.

## Design questions from run 2 (answered, 2026-12-15)

- Machines' "01" and "02" section numbers stay: they are the Industrial instrument's section index,
  used on every page. The sentinel doesn't flag them.
- Worker tools' bare fractions went to A1, who gives each figure its unit word ("1/4 busy",
  "1/2 open") with the full meaning in its tooltip.

## P6. One way to turn an error into a sentence (open, 2026-12-16)

**What.** Eight functions named `sentence` or `capitalize`, in `ftll-ui` (5), `ftll-client`,
`ftll-commander` and the CLI, with five behaviours. `create`'s never capitalises; automations' adds
a full stop after "?" ("Failed?."); accounts' and onboarding's trim and fall back to "Something went
wrong."; secrets' only capitalises. The same backend error reads differently on different screens.

**Proposal.** One `ftll_design::text::sentence`, behaving as accounts' does today, for every UI
caller. The client, commander and CLI keep theirs, since they word text for other readers. This
changes a few messages slightly (the "?." case, and capitals in create's), so it wants a yes.
Onboarding's copy is identical to accounts' and goes first, once O2's sweep lands.

## P7. A type scale for `ftll-ui` (done, 2026-12-19)

**What.** `ftll-ui` (outside scenes) calls `brand::geist` and `brand::mono` with inline numbers 524
times, in 101 distinct size, weight and line-height combinations, 57 of them used once. Sizes run
11, 11.5, 12, 12.5, 13, 13.5, 14 and on up to 34 (20 sizes), and there are 15 weights (400, 425,
450, 480, 500, 510, 550 and more). Code mode's new files added 65 of these. `ftll-design` already
names a few per subject (`theme::files`, `theme::terminal`, `theme::text`), but most screens pick
their own.

**Proposal.** A hand-picked scale of about eight roles in `ftll_design::theme::text` (body, body
strong, label, meta mono, code, title, heading, figure), taken from the combinations Paper's boards
use most, and every inline spec moved onto the nearest role. Half-point sizes and in-between weights
go. This moves pixels on most screens, so it is a design call for the coordinator. Once it lands,
check 8 in `scripts/slop-check.sh` would fail on an inline `brand::geist(` or `brand::mono(` with
numbers outside `ftll-design`, as a ratchet on the count (PATTERNS 5).

**Decision.** Yes, from the coordinator: roles from Paper's Code mode boards and Construct study 01,
with Paper's value winning where a role moves a pixel. Done as 14 roles in `ftll_design::theme::font`
(11 Geist, 3 Geist Mono); all 577 Geist and Geist Mono specs in `ftll-ui` use them, and check 8 holds
the count at zero. Fourteen rather than eight, because Paper's own boards separate these steps
(12/13/14/15 pt text, the Construct's 18 pt question, a 17 pt headline, a 21 pt heading).

## P8. `ftll-mcp`'s coverage table has no reader (done, 2026-12-20)

**What.** `ftll_mcp::coverage` (646 lines) names, for every protocol command, request kind and app
action, the agent tool action that reaches it or the reason it's left out. The tests that read it
(against `ftll-protocol`'s source and `ftll-ui`'s action registry) went in the 2026-12-17 small-crates
cut, so nothing reads the table now and it drifts silently. Its module doc, COMMANDER.md §1109 and
PARITY.md's MCP row still say a test holds it, and common.md's "MCP coverage" rule leans on it.

**Proposal.** Either delete it and the claims (git keeps the reasons), or keep it as the written
record of what agents are kept from, with the claims rewritten to say no test checks it. Re-adding a
check is out under the prototype rules. Check 9 exempts the file until this is decided.

**Decision.** Delete, from the coordinator, after checking that no value-carrying command it excluded
(secrets, keys, sign-in, pairing, the vault: 23 commands) has an `ftll_*` tool action. None does:
`request_secret` takes only a name, `build` names vault secrets as `secret:NAME` for the construct
to inject, and the `vault` row is `account.list` (names and states). Done: the table, its exemption
in check 9 and the claims in COMMANDER.md, PARITY.md and CONTRIBUTING.md are gone; common.md's rule
now asks for the action or a reason in the commit.

## P9. `ftll-design`'s rendered lint has no caller (done, 2026-12-20)

**What.** `audit::render` (691 lines) has `lint`, `amber`, `layout`, `rows_aligned`, `min_readable`
and `Problem`, the DESIGN-v3 §9.4 rendered checks, and no test or code calls them since the UI tests
were cut. What is used: `MAX_BLUR_SPAN` (two screens size a blur by it) and eight row trace names.
Its sibling `audit::source` went this run, once its last entry point did.

**Proposal.** Move `MAX_BLUR_SPAN` and the trace names to `theme` (they're tokens), delete the rest of
`audit::render`, and reword about eight comments that say "the rendered lint" does something. This
drops a design check the prototype phase isn't running, so it wants a yes.

**Decision.** Yes, from the coordinator. Done: `MAX_BLUR_SPAN` is in `theme::glass` and the eight
row trace names in the new `theme::trace`; `audit::render` is gone, with `Theme::roles` and the two
role lists only it read. `audit` keeps `contrast`. The comments and design docs (v2-glass §8.3,
DESIGN.md's audit lines) say the lints aren't run in the prototype phase.

