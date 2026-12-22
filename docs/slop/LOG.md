# Log

One entry per sentinel run, newest first.

## 2026-12-22, run 12

**Since run 11.** One commit: restart recovery scans the transcript table in order (`5b9b660d1`).
Clean.

**Scope.** Main from `f8ebf8fae` to `5b9b660d1`. Deep area: `ftll-protocol`.

**Found.**
- `ftll-protocol`: 23,174 lines, 0.19% copied, no TODOs, one `#[expect]` with a reason. All 242
  `MAX_*` and limit constants are read by code, not only named in comments.
- 94 hand-written character checks across `native/`. One alphabet, letters and digits with `.`, `_`
  and `-`, appeared 16 times in five crates (protocol 9, commander 3, CLI 2, satellite 2).

**Fixed.** `ftll_protocol::ids::is_plain` holds that alphabet; the 16 sites call it and keep their
own length, first-character and `..` rules. The same strings pass and fail as before: `bytes()`
and `chars()` agree on an ASCII-only test.

**Guards.** Check 11 in `scripts/slop-check.sh` fails on a new hand-written copy in an `.all(...)`
validator. A per-character sanitizer (`loadout/import.rs`) isn't one, and isn't matched.

**Research.** OWASP's Input Validation Cheat Sheet (PATTERNS 13).

## 2026-12-21, run 11

**Since run 10.** Two commits: Construct's own tools skip the approval prompt and a run waiting
only on the user stops holding updates back after an hour (`f8ebf8fae`), and a restart skips a
second transcript scan (`e22a99a08`). Clean. `holding_update` reads a store error as "no open
requests", which keeps the run holding: the safe side.

**Scope.** Main from `10e61cd08` to `f8ebf8fae`. Deep area: `ftll-otlp`.

**Found.**
- `ftll-otlp` is in good order: 593 lines, no copies, every network step loopback-only and timed,
  the queue bounded. Its module doc opened with a unit code, "(N3/S5)".
- That class across `native/`: 260 doc-comment lines in 174 files named a wave unit. P1 decided in
  run 1 that they go as each file came up; the rotation never did it. About 300 plain `//` lines
  carry codes too, mostly the shared-enum block markers common.md asks for.

**Fixed.** The codes are gone from every `///` and `//!` line ("Auto-updates (U7): …" reads
"Auto-updates: …"). Comments only; no protocol bump, since no schema hash covers doc text.

**Guards.** Check 10 in `scripts/slop-check.sh`: no unit code in a doc comment.

**Research.** The rustdoc book on who documentation is for (PATTERNS 12). A Google Testing Blog
"Code Health" post on comments was a candidate, but its text didn't load, so it isn't cited.

## 2026-12-20, run 10 follow-up (coordinator decisions)

**Fixed.** GENERATIVE-CANVAS.md says the 48 KiB patch cap is the only bound on a patch's ops. The
claim that `ftll doctor` reports a link stuck on n0's relay is gone from COMMANDER.md and
`ftll-link`'s path watcher, and DECISIONS.md marks it planned and not built. `tools::outside` says
its list is the boundary thread-only tools must never cross. `FONT_LICENSE` and `FTLL_N0_RELAY`
stay as they are, by decision.

## 2026-12-20, run 10

**Since run 9.** One commit: `ftll up` looks for OpenCode while the Construct opens (`10e61cd08`).
Clean, and it drops a unit-code comment.

**Scope.** Main from `48280bc49` to `10e61cd08`. Deep area: `ftll-opencode`.

**Found.**
- `ftll-opencode`: 0.50% copied, no TODOs, two lint suppressions with reasons. `session.rs` is
  4,943 lines (P3, deferred). The URL-segment check for OpenCode ids was written out twice
  (`credentials.rs`, `providers.rs`).
- Across `native/`: 15 `pub const`s that nothing names, the class check 9 missed. Four had been
  replaced by other code (`MAX_REPOS` by `MAX_GITHUB_REPOS`, `MAX_PAYLOAD_ITEMS` by `MAX_HOOK_BODY`,
  `visual::SCATTER_SERIES` by `ftll-chart`'s own, `mark::BRAND` by `SMALL`); `THREADS_ONLY` and
  `UP_LISTENING` were deleted tests' expectations; the rest were never used.
- Three of them described something that isn't true, so they went to the coordinator: the canvas's
  `MAX_OPS` (GENERATIVE-CANVAS.md promises 64 ops per patch; only the 48 KiB byte cap is applied),
  `STUCK_ON_N0` ("`ftll doctor` says so"; it doesn't), and `FONT_LICENSE` ("for exported visuals";
  nothing included it).
- `FTLL_N0_RELAY` is still read from the environment by every build, documented for tests and
  offline development. Not a pure seam, so it stays.

**Fixed.** `ids::is_segment` holds the URL-segment rule for both callers, each with its own error
text. The 15 constants are gone (and an import one of them used); no value any code read changed.

**Guards.** Check 9 now covers `pub const` and `static` as well as `pub fn`.

**Research.** Parse, don't validate (PATTERNS 11).

## 2026-12-20, run 9 follow-up (coordinator decisions)

**Fixed.**
- P8: `ftll_mcp::coverage` is deleted. First, its 23 value-carrying exclusions (secrets, keys,
  sign-in, pairing, the vault) were checked against every `ftll_*` tool, by command name and by
  protocol variant: none is a tool action. Check 9's exemption and the claims that a test holds
  coverage (the module doc, COMMANDER.md, PARITY.md, CONTRIBUTING.md) are gone.
- P9: `audit::render` is deleted; `MAX_BLUR_SPAN` moved to `theme::glass` and the row trace names to
  `theme::trace`. `Theme::roles`, `Palette::roles` and `syntax::roles` went with it (only the lint
  read them). Comments and the design docs say the lints aren't run in the prototype phase.
- No screen or behaviour change: the constants keep their values and the rows their trace names.

**For later.** Eight `pub` constants in `ftll-design` that nothing names (`PANEL_TABS_FULL`,
`CHIP_ALPHA`, `ICON_TILE`, `HERO_GAP`, `mark::BRAND`, `text::AUTHOR`, `SCATTER_SERIES`,
`FONT_LICENSE`). Check 9 only reads functions; these predate the lint's removal.

## 2026-12-20, run 9

**Since run 8.** Three commits after the type scale: the monogram's weight, the canvas's confirms
sharing a row under the composer (`8a7508f11`), and the Construct's migrations reordered for a faster
first launch (`48280bc49`, each subject's steps unchanged). Nothing to fix.

**Scope.** Main from `7d75f5696` to `48280bc49`. Deep area: `ftll-mcp`.

**Found.**
- `ftll-mcp`'s tools are clean: 0.17% copied, no TODOs, no suppressions. Its biggest file,
  `coverage.rs`, has no reader since the 2026-12-17 test cut, and three docs still say a test holds
  it (P8).
- Across `native/`: 61 `pub fn`s whose name is written only at their definition, in 11 crates.
  Test seams (`Core::set_clock`, `Provision::set_provider`, `set_pinner`, `set_layout`, the
  provision mock's `with_exec`, `set_faults`, `insert_foreign`, `delete_outside`, `Ledger::in_memory`,
  six `ftll-testkit` helpers), test-only entry points (`serve_stream`, `run_with_tools`,
  `Store::append_events`), four scene functions no registry lists, and `audit::source`'s
  `lint_crate`. rustc can't see them: a library's reachable `pub` items count as API (PATTERNS 10).
- `audit::render`'s lints are test-only too, apart from one constant and the trace names (P9).

**Fixed.** The 60 outside `coverage.rs` are gone (`lint_text` turned up once `lint_crate` went),
with what only they used: two private helpers, an import, an empty `impl`, and then the rest of
`audit::source`, which no caller was left for. Its three citations in comments now say what holds.
914 lines out of `native/`, no behaviour change.

**Guards.** Check 9 in `scripts/slop-check.sh`: a `pub fn` whose name appears only once in `native/`.

**Research.** rustc's `unreachable_pub` and `dead_code_pub_in_binary` (PATTERNS 10).

## 2026-12-19, run 8 follow-up (coordinator decisions)

**Fixed.**
- Search left the mode rail the same way Inbox did: Paper's rail has neither. The sidebar's search
  button, ⌘⇧F and the command palette stay. The rail's `SEARCH` glyph and the unused `THREADS`
  glyph are gone.
- P7: `ftll_design::theme::font` holds 14 type roles from Paper's Code mode boards and Construct
  study 01. The 577 numbered `brand::geist` and `brand::mono` specs in `ftll-ui` (104 combinations)
  use them, in four batches (mono, 12 and 13 pt, 14 and 15 pt, headings). Geist Pixel, the
  wordmark, stays in `brand`.
- Visible changes, checked with snaps of code-idle, code-approval, code-changes, construct-live and
  canvas-decision, dark and light: the changes panel's diff rows go from 23 to 20 pt, Paper's
  value on board 04; elsewhere lines move by 1 or 2 pt. Screens outside those scenes, where
  24 to 26 pt headings become 21 pt, weren't snapped.

**Guards.** Check 8 in `scripts/slop-check.sh` fails on numbered type in `ftll-ui`.

## 2026-12-19, run 8

**Since run 7.** C1's Code mode shell (the sidebar, the floating mode rail, the composer, the thread
and `theme/code.rs`), G1's full-screen Construct mode (`chief/shell.rs`), docked terminals, the
review inspector, and two canvas confirm fixes.

**Scope.** Main from `aced055a2` to `7d75f5696` (11 commits, about 4,000 lines). Deep area:
`ftll-link`.

**Found.**
- The guards held: `scripts/slop-check.sh` passes, and copied Rust is 0.43%. The new UI is 0.16%
  copied, with no TODOs and no off-token colours (the swatches all live in `theme/code.rs`).
- Inbox was offered twice in Code mode: a row in the sidebar under New thread, with its count, and
  a key on the mode rail, with the same count as a badge. Paper's Code boards (`code-mode/01` to
  `07`) draw Inbox only in the sidebar, and its Construct board (`construct-mode/overnight`, 01)
  has no Inbox on the rail. The `view.inbox` key and the menu still reach it from Construct mode.
- The type scale has drifted: 101 distinct inline type specs in `ftll-ui`, 65 of them added by Code
  mode (P7).
- Search is also both a rail key and a sidebar icon, and Paper's rail doesn't show it either. That
  one wasn't asked about, so it went to the coordinator.
- DESIGN.md §17 still described the old six-key rail with Inbox at the top.
- `ftll-link`: no TODOs, one `#[expect]` with a reason, 0.53% copied. The copy was the timed flush
  in the link's and a lane's write loops.

**Fixed.**
- The rail's Inbox key and its badge are gone (`sidebar/rail.rs`), and DESIGN.md §17 and the
  motion table describe the rail as built. Snaps before and after, Code and Construct, dark and
  light, are in the worktree's `.snaps/`.
- `ftll-link`: one `flush` helper beside `put`, the same message ("a flush stalled") for both loops.

**Guards.** None this run. P7 names the check that would follow a type scale.

**Research.** Refactoring UI on type scales (PATTERNS 9).

## 2026-12-19, run 7

**Since run 6.** Two commits: the swarm's refused-thread retry (`aced055a2`) and a sooner OpenCode
readiness check (`5b0a10a67`). Nothing to fix in either.

**Scope.** Main from `8e7007eb5` to `aced055a2`. Deep area: `ftll-keychain`.

**Found.**
- Log spam in the real Construct log (8 hours, 82,468 lines): 74,876 are one warning,
  `swarm_discovery::socket: error sending mDNS: No route to host (os error 65)`, about 2.6 a
  second. iroh's mDNS lookup warns on every failed send; the crate's multi-interface path already
  says "not repeated while it persists", the single-socket path doesn't.
- The other repeats are real failures, not noise: 5,413 `captain::wake` "could not make the named
  swarm's thread yet" and 2,124 `ftll_opencode::session` "could not read the session" lines, all
  `LocationNotFoundError` on a deleted scratch folder. `8e7007eb5` fixed the cause; they stop at
  14:34 and 08:31. They stay visible.
- `ftll-keychain`: one 460-line file, no copies or TODOs. Its three `#[allow(unused_variables)]`
  carry a reason and must stay `allow`, since they only fire on a platform with neither keychain.

**Fixed.** `native/apps/cli/src/noise.rs`: a layer ahead of the output layers in `ftll up`,
`ftll commander` and `ftll satellite` shows the first of each distinct "error sending mDNS"
message, then logs `repeated: <message> count=N minutes=10` once per 10 minutes. The crate's other
warnings and any new error text pass straight through. Applied this way, the log above would hold
about 50 summary lines instead of 74,876.

**Guards.** The layer's table (`REPEATS`) is where the next expected repeat goes (PATTERNS 8).

**Research.** rsyslog's repeated-message reduction and journald's rate limit (PATTERNS 8).

## 2026-12-19, run 6 follow-up (coordinator decision)

**Fixed.** The owner's first name in what Iris reads and in the docs about the product: 18 in
`native/` (the canvas `skill.md`, the `ftll_canvas` tool description and its `apply` note, the
Construct's instructions, and comments in `ftll-canvas`, the commander's canvas and a scene), and
32 in `docs/` (GENERATIVE-CANVAS.md and the canvas gallery). Each now says "the user", with
"they" for the 9 he, him and his. History stays as written: dated quotes, ARCHITECTURE-THREADS'
record, DECISIONS, this log, and DEPLOY.md, where "Dan's Projects" is the Vercel team's name.

**Guards.** Check 7 in `scripts/slop-check.sh` fails on the name anywhere under `native/`, since
any of it can reach a model.

## 2026-12-19, run 6

**Since run 5.** The generative canvas: the new `ftll-canvas` crate (the language, catalog and Rune
renderer), Construct mode in `ftll-ui/src/chief`, and the commander's `canvas` module, protocol 156.

**Scope.** Main from `4fa744598` to `8e7007eb5` (70 commits, about 13,000 lines). Deep area:
`ftll-design`.

**Found.**
- The guards held. Copied Rust is 0.43%, and `cargo machete` is clean on the new crate.
- `ftll-canvas` and `chief` are in good shape: 0.35% copied between them, every colour and radius
  from tokens, one lint suppression (with a reason, in an example), no TODOs. Clippy pedantic finds
  only casts and `#[must_use]`, as everywhere else. The functions that may panic are scene fixtures.
- The canvas's new MCP tool copied `failed` from its neighbours: 7 identical `failed` (one named
  `internal`) and 4 `refused` helpers for the commander tools' `Done`, a second `failure` for a bare
  `ToolResult`, and the "FTLL's construct failed" text built inline 13 more times.
- Check 5's ban was being dodged by renaming: 9 copies of `RpcError::internal` and `bad_request`
  named `failed`, `io` and `bad_request` in the satellite (build, clone, create, git restore,
  manage, terminal, transfer) and the commander's placement.
- Prompt text names the user: the `ftll_canvas` tool's note ("while Dan reads"), the Construct's
  system text ("where Dan decides") and the canvas `skill.md` call the person at the machine Dan,
  so every user's Iris would. That changes what the model reads, so it went to the coordinator.
- `ftll-design`: no copies or suppressions; `gallery/screens.rs` is the biggest file (1,266 lines).

**Fixed.** `Done::failed` and `Done::refused` constructors and one `tools::failure`; the 12 helper
copies and 13 inline texts use them. The 9 renamed `RpcError` copies call `RpcError::internal` and
`RpcError::bad_request`. No message changes: every replacement has the same body.

**Guards.** Check 5 matches the copied body under any function name, for `RpcError`, `Done` and
`ToolResult` (PATTERNS 7).

**Research.** The Rust API Guidelines, C-CTOR (PATTERNS 7).

**For later.** 11 closures `let internal = |e| RpcError::new(ErrorCode::Internal, e.to_string())`
in the commander and satellite could be `map_err(RpcError::internal)`. Check 5 doesn't see closures.

## 2026-12-18, run 5

**Since run 4.** The prototype phase: a deletion swarm cut the tests from 2,382 to 154, and
`scripts/e2e/` went with them.

**Scope.** Main from `6a93c960f` to `4fa744598` (64 commits). Deep area: `ftll-commander`.

**Found.**
- Seams only deleted tests used: `FTLL_TEST_GITHUB_PORT`, `FTLL_TEST_SLACK_ADDR` and the transfer
  `transfer.halt` file in the commander; `FTLL_GH` and `test-policy.json` in the satellite. All
  were behind `test-seams`, which `ftll-cli`'s dev-dependencies turned on, so workspace test builds
  of `ftll` compiled them in (PATTERNS 6). The doctor also read `FTLL_GH` in real builds, where the
  satellite ignores it.
- Deep area: two seams compiled into every commander, with no callers left:
  `Core::crash_after_next_mirror` (a flag checked on every ingest, and `Error::Crashed`) and
  `memory::CRASH_AFTER_RENAME` (a global mutex locked on every memory write).
- Docs naming what the cut deleted: `scripts/e2e/studio-probe.sh`, and 17 test functions in REPOS,
  SECRETS, ISSUES, COMMANDER, DESIGN and FLEET. COMMANDER.md also described a 500-seed move
  simulation that no longer exists. PARITY.md's evidence column names 113 deleted tests.
- A real gap: `ftll-design`'s test that regenerated (`FTLL_BLESS=1`) and checked the agent-visual
  stylesheets in `ftll-visual/assets/` was cut, so nothing keeps them in step with the tokens.
- `ftll-commander` otherwise: `hub/board/mod.rs` is 2,507 lines, the biggest file.

**Fixed.**
- Removed the six seams, `GitHub::point_at`, the Slack loopback client, the commander's
  `test-seams` feature and `ftll-cli`'s dev-dependency entries. The doctor looks for `gh` on PATH
  only.
- Docs and comments name only what exists. DESIGN, VISUALS and `theme/visual.rs` now say nothing
  checks the stylesheets.

**Guards.** Check 6 in `scripts/slop-check.sh`: every `scripts/…` path in tracked text exists, and
every test or function a doc names (outside PARITY.md and docs/slop) is defined in `native/`.

**Research.** Cargo's resolver 2 and dev-dependency feature unification (PATTERNS 6).

**For later.** PARITY.md's 113 stale evidence names, once its owner rewrites the evidence column;
then drop its exclusion from check 6. A small generator for the visual stylesheets, if the
coordinator wants one.

## 2026-12-17, run 4

**Since run 3.** P6 merged (#157, one `text::sentence` for UI errors), P5 step 2 (#158, the commander
on `ftll-blobs`), and the last lint reasons with `clippy::allow_attributes_without_reason` on (#159).
Linux CI caught four `cfg_attr` suppressions that the macOS lint never expands; they got reasons
before #159 merged.

**Scope.** Main from `79fc72ec2` to `6a93c960f` (231 commits, about 114,000 lines). Deep area:
`ftll-client`. From this run, a change goes straight to main after local checks.

**Found.**
- The guards held. Copied Rust fell from 0.76% to 0.46%, and `cargo machete` is clean.
- 38 module copies of the two `RpcError` constructors, all now in files no branch is editing.
- The six new "TODO"s are a test fixture's name (`TODO_ITEMS`), not notes.
- `ftll-client`: clean. Its `connection.rs` is the biggest file (1,671 lines); its own `sentence`
  words link errors and stays out of P6.

**Fixed.** The 38 copies go for `RpcError::internal` and `RpcError::bad_request`, along with
`release/fleet.rs`'s `bad(&str)`. Child modules that imported a parent's copy call the
constructor too: 58 files in all. The satellite orchestrator's `internal` stays,
since it also logs.

**Guards.** Check 5 is now a ban (no module copy at all). Check 4's limit drops from 1% to 0.6%.

**Research.** qntm, Ratchets (PATTERNS 5).

## 2026-12-16, run 3

**Scope.** Main from `ef07e68fc` to `79fc72ec2` (about 75 commits and 37,000 lines: the fleet map,
repos through the commander, Construct, the Vault, the brand, onboarding, autopilot), much of it
written by another model. Deep area: `ftll-chart`.

**Found.**
- The guards held: `scripts/slop-check.sh` and `cargo machete` pass on the delta. Copied Rust rose
  from 0.74% to 0.76%.
- 60 identical copies of two error constructors (`fn internal(error) -> RpcError`,
  `fn bad(message) -> RpcError`) across the commander and the satellite.
- Eight functions named `sentence` or `capitalize` with five behaviours: some trim, some capitalise,
  some add a full stop after "?". Error copy varies with them (P6).
- 43 lint suppressions, none with a reason; nine silenced nothing on macOS.
- `ftll-chart`: clean. Some public items are used only inside it, but they are the spec's limits and
  `Plot`'s field types.
- Size: `onboarding/view.rs` is 2,171 lines (O2's sweep has it open).
- No tracked caps: the design audit already bans `.tracking(` outside `label()`, and the UI only
  tightens display type.

**Fixed.**
- `ftll-blobs` (P5 step 1): the satellite's blob store as its own crate, with a test that no name
  from a link reaches the filesystem outside the store.
- `RpcError::internal` and `RpcError::bad_request`; 18 modules drop their copies (192 call sites).
- Suppressions: two stale ones removed; twenty gain a reason; the platform-independent ones become
  `#[expect]`.

**Guards added.** Check 5, a ratchet on modules' own RpcError constructors (39 left).

**Research.** Lint reasons and `#[expect]` (PATTERNS 4), and ratchets (PATTERNS 5).

**Waiting.** P5 step 2 (the commander onto `ftll-blobs`) and removing the satellite's re-export wait
for O2's Construct sweep, which edits `transfer.rs`, the commander's `lib.rs` and the satellite's
server module. Turning on `clippy::allow_attributes_without_reason` waits for the 17 bare
suppressions in busy files. Three stale ones there too: `protocol/command.rs`,
`satellite/loadout/mod.rs`, and a test's `dead_code` in `commander/tests/it/tools.rs`.

## 2026-12-15, run 2

**Scope.** Main from `a0be43f6d` to `d4145e715` (45 commits, about 14,900 lines: fleet roles, Baku and
the 3D tab, Boat, Secrets, This Mac, motion). Deep area: `ftll-backend`.

**Found.**
- `scripts/slop-check.sh` and `cargo machete` pass on the delta: the guards held.
- jscpd over the changed Rust: 0.29% copied; over all Rust outside tests, 0.74%. Seven copies of
  one inline error row in six views; the commander's two `relay`s (screens, terminals), which differ
  on purpose; `blobs.rs` in both roles, about 190 lines (P5).
- No new size outliers (the biggest new file is 1,079 lines).
- `ftll-backend`: clean. Every trait method has callers, every public item is used, and
  `unsupported!` makes each backend name what it lacks. The trait is large (about 30 methods)
  against its own "keep this trait small", but with one real backend that's a note, not a fix.
- UI review (deslop-ui, from B1's and V1's latest snaps of Worker tools, the 3D tab and Machines
  with Boat): no Tier 1 tells. Two questions for the design owner: the "01" and "02" numbers on
  Machines' two sections carry no information, and Worker tools' bare fractions ("1/2", "1/4")
  don't say what they count. The ellipses are all `…`, and "added Sea" is an object's name.
- Pedantic leads: deferred while P1's release gates load the machine.

**Fixed.** The last old SHA and PR number (`ftll-commander` perf test) now that F1 landed, and checks
2 and 3 cover every file (#69). `parts::failure` replaces six hand-built error rows.

**Guards added.** Check 4: copied Rust above 1% fails (jscpd, 0.74% today).

**Research.** Sandi Metz, The Wrong Abstraction (PATTERNS 3).

**Not done.** Fresh `--snap` renders: the machine was at load 43 with release gates, so the review
used the owning units' renders from today instead.

## 2026-12-15, old commit SHAs (coordinator's go-ahead)

**Fixed.** Comments and docs that cited a commit from main's history before the move to the public
repository ("(main 9d70ed0)", "the review of 067b541"): DESIGN.md §8 (12, now dated through the
cutover map), `ftll-opencode` (1), `ftll-satellite` (7) and `ftll-ui` (10). Measurements keep their
numbers.

**Guards added.** Check 3 in `scripts/slop-check.sh`: "main <sha>" or "review of <sha>" in a Rust
comment.

**Skipped.** `ftll-commander/tests/it/perf.rs` (F1's `feat/fleet-roles-ui`), excluded from checks 2
and 3 until it lands. Records that name the commit they were written against (DECISIONS.md, the
status lines of COMMANDER.md and FLEET.md) stay as history.

## 2026-12-15, run 1 follow-up (coordinator decisions)

**Fixed.** Prose em dashes in COMMANDER.md (31 lines) and DECISIONS.md (1). P2's watchdog fallback
went to U7.

**Guards added.** `scripts/slop-check.sh`, run by the CI job `slop` and `task lint:slop`: it fails on
an em dash in Markdown prose or in a Rust string. Allowed: a table cell holding only the dash, the
dash in backticks, and `ftll loadout`'s output line.

**P1.** Comments that cited "review of #5", "(#363)" and the like now say what broke or what
the test shows, in `ftll-client` (2 files), `ftll-satellite` (7) and `ftll-ui` (2). One pull request
per crate. The check in `scripts/slop-check.sh` now fails on "review of #N", "PR #N" and "(#N)" in a
Rust comment.

**Skipped, for a later pass.** `ftll-commander/tests/it/perf.rs`: F1's local branch
`feat/fleet-roles-ui` edits it. It is excluded from the check until that branch lands.

**Found for later.** Comments and docs that cite old main SHAs ("(main 9d70ed0)") point at the
rewritten private history: 10 in `ftll-ui`'s sidebar, palette and perf tests, 2 in the satellite
simulation scenarios, and 12 in DESIGN.md §8's measurements. Those perf files are the perf units'
(A1, Q2), so this waits for a window when they're quiet.

## 2026-12-15, run 1

**Scope.** First run: the whole workspace once at `f28f03a1d`, for dependencies and stale names.

**Found.**
- `cargo machete`: six dependencies listed but unused (ftll-protocol tokio, ftll-commander
  ftll-chart, ftll-release tracing, ftll-secrets tracing, ftll-desktop ftll-protocol, ftll-cli
  toml). Each was confirmed by grep.
- The retired name `ftlld` in 50 comments, assertion messages, a log line, two test names, the
  design gallery's copy, two crate descriptions and ARCHITECTURE.md.
- 35 doc comments that cite "review of #5", a pull request now only in the private archive, and
  about 200 unit codes in comments (proposal P1).
- Size outliers: `ftll-opencode/src/session.rs` is 5,166 lines with a 3,650-line `impl` (P3).
- Clippy pedantic, report only, 7,102 lines. Mostly noise for FTLL (missing `# Errors` sections
  956, `#[must_use]` candidates 1,426, doc backticks 648, casts about 650). The signals worth
  following up are identical match arms (95, duplication), redundant closures (130) and arguments
  passed by value but never consumed (93).
- Em dashes: 31 prose lines in COMMANDER.md, 1 in PARITY.md, and one CLI output line (P4).

**Fixed.**
- Removed the six unused dependencies.
- Said "the satellite" (or `ftll --watchdog`, or the commander) wherever text said `ftlld`. Data file
  names, the persisted reason and the watchdog's fallback executable stay as they are (P2).

**Guards added.**
- CI job `native-deps` runs `cargo machete` 0.10.1; `task lint:native-deps` runs it locally.

**Research.** Unused-dependency tools compared (PATTERNS 1), and matklad's "name, don't link"
(PATTERNS 2).

**Not done this run.** The `deslop-ui` pass over snapshots: the machine gate was full all run, so a
desktop build waits for the next run.

**Pull requests.** #18 (unused dependencies and the machete guard, merged `f992cb3f4`), #20 (the
`ftlld` name, merged `661c6215e`), and this log's own pull request.
