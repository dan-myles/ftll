# Patterns

Patterns taken from outside FTLL. Each one gives the source, what we took, what we left out, and
why. Outside advice is input, not law; a pattern earns a place here only when it beats ours for
FTLL's goals: native, fast, small and clear.

## 1. Unused dependencies: `cargo machete` in CI, not udeps or the rustc lint (2026-12-15)

**Found.** Six dependencies listed but never used, in six crates, most likely left behind when
code moved between crates.

**Sources.**
[cargo-machete's announcement](https://bouvier.cc/2022/04/27/cargo-machete/),
[Rust Project Primer: unused dependencies](https://rustprojectprimer.com/checks/unused.html),
[rust-lang/rust#72702](https://github.com/rust-lang/rust/pull/72702) on `unused_crate_dependencies`, and
[Bevy's discussion of machete in CI](https://github.com/bevyengine/bevy/issues/12180).

**Took.** `cargo machete` as a CI job (`native-deps`) and a Taskfile task. It searches sources
rather than compiling, so it runs in about a second on stable, and it doesn't miss a crate that is
used only through another one.

**Left.**
- `cargo udeps`. It is more precise because it compiles, but it needs nightly and a full build per
  run. FTLL pins stable to match Rune, and CI build time is a user concern. The sentinel may run it
  by hand now and then as an audit.
- rustc's `unused_crate_dependencies`. Cargo passes every dependency to every target (lib, tests,
  bins), so it reports dev-dependencies as unused in the lib and vice versa. rustc's maintainers
  advise against it under Cargo.

**The catch, and our rule.** Machete can't see a crate used only through a derive or proc macro,
or only from `build.rs`. Bevy's maintainers turned it down for that reason. FTLL has none today. If
one comes up, put it in the crate's `[package.metadata.cargo-machete] ignored` list with a comment
saying why. Don't turn the check off.

## 2. Name things in prose; don't point at history (2026-12-15)

**Found.** 50 places still called the satellite `ftlld`, a retired name, and 35 doc
comments explain themselves as "Regression (re-review of #5)". Since the cutover to the public
repository, `#5` points at another repository's pull request.

**Source.** matklad, [ARCHITECTURE.md](https://matklad.github.io/2021/02/06/ARCHITECTURE.md.html):
"Do name important files, modules, and types. Do not directly link them (links go stale)." and
"only specify things that are unlikely to frequently change."

**Took.** A comment or doc names the thing as it is called now, and says the invariant it protects,
not which review found it. History lives in git (`git log -S`, `git blame`), which can't go stale.

**Left.** matklad's "revisit it a couple of times a year" cadence for architecture docs. The
sentinel's rotation already reaches `docs/` every round, which is more often than that.
