# Log

One entry per sentinel run, newest first.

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
status lines of COMMANDER.md and FLEET.md, E2E-AUDIT.md) stay as history.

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
