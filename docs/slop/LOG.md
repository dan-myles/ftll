# Log

One entry per sentinel run, newest first.

## 2026-12-15, run 1 follow-up (coordinator decisions)

**Fixed.** Prose em dashes in COMMANDER.md (31 lines) and DECISIONS.md (1). P2's watchdog fallback
went to U7.

**Guards added.** `scripts/slop-check.sh`, run by the CI job `slop` and `task lint:slop`: it fails on
an em dash in Markdown prose or in a Rust string. Allowed: a table cell holding only the dash, the
dash in backticks, and `ftll loadout`'s output line.

**Next.** P1 file by file (the `#N` comments), then its guard goes into the same script.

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
