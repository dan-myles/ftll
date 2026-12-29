# Slop

Slop is what accretes when agents keep adding code: helpers copied between crates, dependencies
nobody uses, names that outlived what they named, comments that tell the story of a pull request,
and decoration in the UI. The slop sentinel (unit S1) runs a routine twice a day, at 09:00 and
21:00, to find it, fix what is small, and add a check so the same kind can't come back.

| File | What it holds |
| --- | --- |
| [STATE.md](STATE.md) | the cursor: what main was reviewed up to, and the next deep area |
| [PATTERNS.md](PATTERNS.md) | patterns adopted from outside, with the source and what we took and left |
| [PROPOSALS.md](PROPOSALS.md) | changes too big or too opinionated for a cleanup pull request |
| [LOG.md](LOG.md) | one entry per run: found, fixed, guards added, pull requests |

## Each run

1. **Scope.** Everything merged to main since the cursor, and one deep area from the rotation.
2. **Detect** with tools first: `cargo machete`, clippy pedantic as a report, knip and jscpd in
   `web/`, size and name outliers, then the `deslop-ui` and `unslop` skills over changed UI and copy.
3. **Research** one or two patterns that bear on what turned up. Outside advice is input: adopt
   it only when it beats what FTLL does for being native, fast, small and clear, and write down why.
4. **Fix** small, behaviour-preserving things, one kind per pull request. Behaviour, design and
   protocol changes go to the coordinator; bigger refactors go to PROPOSALS.md.
5. **Prevent.** Each run leaves at least one more automatic check: a lint, a CI step, a test, or
   a line in AGENTS.md or STYLE.md.
6. **Report** in LOG.md and to the coordinator.
