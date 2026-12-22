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

## 3. Extract identical copies only; keep copies that differ on purpose (2026-12-15)

**Found.** jscpd over the Rust outside tests: 0.74% of lines in exact copies. Seven of them were one
inline error row in six views; two were the commander's `relay` for screens and terminals; about 190
lines are `blobs.rs` in both the commander and the satellite.

**Source.** Sandi Metz, [The Wrong Abstraction](https://sandimetz.com/blog/2016/1/20/the-wrong-abstraction):
"duplication is far cheaper than the wrong abstraction", and "if you find yourself passing
parameters and adding conditional paths through shared code, the abstraction is incorrect."

**Took.** Extract only when the copies are the same, so the shared code needs no mode parameter.
The error row became `parts::failure`. The two `relay`s stay apart: a screen stops when the app
stops watching, a terminal half-closes and keeps its output flowing, and a shared one would need
exactly the mode flag Metz warns about. A 1% ratchet (check 4) keeps copying from creeping up
without forcing early abstractions.

**Left.** Her remedy of inlining a bad abstraction back into its callers: we haven't found one yet.
The "rule of three" as a hard count: two identical security-sensitive copies (`blobs.rs`) are
worth one owner sooner (proposal P5), and seven loose look-alikes may still differ on purpose.

## 4. Every lint suppression says why, and `#[expect]` where it can go stale (2026-12-16)

**Found.** 43 `#[allow]`s and no `#[expect]`s. Turning them all into `#[expect]` for one clippy run
showed nine silencing nothing on macOS. Two were stale outright (`too_many_arguments` on functions
with seven arguments, the default limit); the rest were platform-dependent or in busy files.

**Sources.** Rust's lint reasons and `#[expect]`, stable since 1.81
([RFC 2383](https://rust-lang.github.io/rfcs/2383-lint-reasons.html)), and clippy's
`allow_attributes_without_reason`, a restriction lint whose own rationale is that a reason "may
allow removing `allow` attributes if their purpose is obsolete".

**Took.** A suppression carries `reason = "…"`. A lint that fires the same on every platform gets
`#[expect]`, which fails the build when it stops firing. A platform-dependent one keeps `#[allow]`
with its reason, since `#[expect]` would fail on the other OS. Once the files other branches are
editing are free, the workspace turns on `clippy::allow_attributes_without_reason`.

**Left.** `clippy::allow_attributes` (forbid `#[allow]` outright): it can't express a lint that
fires on one platform only, and FTLL builds on macOS and Linux. Raising
`too-many-arguments-threshold` instead of giving reasons: the limit still catches real sprawl,
and the reasons say what each long list is.

## 5. Ratchets for slop that can't all go at once (2026-12-16)

**Found.** 60 identical copies of two error constructors, 26 of them in files other branches were
editing.

**Took.** Fix what is free, then a ratchet in `scripts/slop-check.sh`: the count may only go down,
and each run lowers it. New copies fail CI at once, without a sweep that collides with every open
branch. The 1% copied-code check (PATTERNS 3) works the same way.

**Addendum (2026-12-17).** [qntm's Ratchets](https://qntm.org/ratchet) has the count fail when it
drops below the limit too, so whoever removes a use must lower the number. Took: a limit that
matches reality. Check 5 became a ban once its count reached zero, and check 4's limit fell from 1%
to 0.6% when the figure reached 0.46%. Left: failing automatically when below. A jscpd percentage
moves with every unrelated change, so S1 lowers it by hand each run instead. qntm's own caveat
holds: a ratchet stops new uses but does nothing to remove old ones, which is why each run also
drains what's free.


## 6. A test seam goes with its last test, and a test-only feature reaches workspace binaries (2026-12-18)

**Found.** The 2026-12-18 test cut deleted the e2e tests but left what they drove: four env-var and
file seams in `ftll-commander` and `ftll-satellite` behind a `test-seams` feature, plus two seams
compiled into every build (a global mutex locked on each memory write, and a flag checked on each
mirror ingest) that nothing set any more.

**Source.** The Cargo reference, [feature resolver version 2](https://doc.rust-lang.org/cargo/reference/resolver.html#feature-resolver-version-2):
dev-dependency features "will not be unified when those same dependencies are used as a normal
dependency, unless those dev-dependencies are currently being built", for example by `cargo test`
or `cargo build --all-targets`.

**Took.** A feature enabled from `[dev-dependencies]` is not confined to tests. When
`scripts/check.sh` runs `cargo build --workspace --all-targets`, `ftll-cli`'s seam features were on
for the `ftll` binary that build produced, so a binary from a workspace test build read
`FTLL_TEST_GITHUB_PORT` and friends. So a seam lives only as long as a test that drives it; when
the last caller goes, the seam goes in the same change. A seam that only code can reach (a method a
test calls) is safer than one an environment variable or a file in the data folder can reach.

**Left.** Moving the remaining satellite seam (the scripted GitHub CLI for `git::`'s pull-request
tests) to a separate crate or a `#[cfg(test)]`-only path. It's reachable only through a method
call, and the test that uses it is one of the 154 kept.

## 7. A shared constructor lives on its type; a guard matches the body, not the name (2026-12-19)

**Found.** Check 5 banned module copies of `RpcError::internal` and `bad_request` by their old
names. The same bodies came back as `failed`, `io` and `bad_request` in nine satellite and
commander modules, and the commander's MCP tools each copied `failed` and `refused` for their
`Done` result (11 copies), plus the "FTLL's construct failed" text built inline in 13 more places.

**Source.** The Rust API Guidelines, [C-CTOR](https://rust-lang.github.io/api-guidelines/predictability.html#c-ctor):
"Constructors are static (no self) inherent methods for the type that they construct."

**Took.** `Done::failed` and `Done::refused` sit beside `Done::kept` and `Done::fresh`, so a tool
writes `Done::failed(error)` without a local helper to copy, the same way `RpcError::internal`
already works. Where the result is a bare `ToolResult` (`map_err` in a closure that returns one),
`tools::failure` is the one place the text lives. Check 5 now matches the one-line body under any
`fn` name, which is what a copy keeps when it gets renamed.

**Left.** A constructor on `ToolResult` itself: it lives in `ftll-protocol`, and the wording names
the construct, which is the commander's to say. An ast-grep rule would match by syntax rather than
text, but it would add a tool to the checks for one rule, and the text form found every copy.

## 8. A repeated warning shows once, then as a count (2026-12-19)

**Found.** One Construct's log held 74,876 copies of `swarm_discovery::socket: error sending mDNS:
No route to host` in eight hours: iroh's mDNS lookup warns on every failed send, and a Mac with an
interface that has no route fails every send.

**Source.** rsyslog's repeated-message reduction ("last message repeated N times") and journald's
`RateLimitIntervalSec`/`RateLimitBurst` (systemd's journald.conf). Both are input, not gospel.

**Took.** rsyslog's shape: the first line of each distinct message shows, and later copies become
a count. FTLL's version is a `tracing_subscriber` layer in the CLI (`noise.rs`) keyed by target and
message text, with a summary line every 10 minutes. It only covers the warnings listed in it, so a
new kind of failure, or another warning from the same crate, still shows at once.

**Left.** journald's volume limit: it drops whatever comes after the burst, real errors included.
Raising the crate's level to `error` would have hidden its socket and actor failures too. A
rate-limit crate would add a dependency for one table of one entry.

## 9. Pick a type scale by hand, before the screens (2026-12-19)

**Found.** 101 distinct inline type specs in `ftll-ui` (P7).

**Source.** Refactoring UI (Wathan and Schoger), "Establish a type scale": most interfaces use too
many font sizes. Define a restrictive scale in advance, and for interfaces pick the values by hand
rather than from a ratio. Input, not gospel.

**Took.** A small hand-picked scale, defined once in `ftll-design`, that screens choose from by role.

**Left.** The modular (ratio) scale the book also describes: it produces fractional sizes, and
Paper's boards already settle on whole points. The book's example values too: FTLL's sizes come from
Paper, not from the book.

## 10. In a closed workspace, a `pub` item with no caller is dead; rustc won't say so (2026-12-20)

**Found.** 61 `pub fn`s with no caller anywhere in `native/`, left by the 2026-12-18 test cut.
`cargo check` was silent about all of them.

**Source.** The rustc lint listing, `unreachable_pub`: it fires for "`pub` items not reachable from
other crates", and is allow-by-default. The neighbouring `dead_code_pub_in_binary` states the rule
behind the silence: "In library crates, public items are considered part of the crate's API and are
not reported."

**Took.** FTLL's crates have no users outside the workspace, so a reachable `pub fn` that nothing in
`native/` names is dead even though rustc counts it as API. Check 9 in `scripts/slop-check.sh` finds
them by name: a `pub fn` whose name is written only once in `native/`. Removing them then lets
`dead_code` find the private helpers that only they used (a second round found 3 more, and a third
emptied `audit::source`).

**Left.** Turning on `unreachable_pub` workspace-wide: it would flag thousands of `pub` items inside
private modules and ask for `pub(crate)` on each, a large churn for a different question (visibility,
not use). Most of the 61 were reachable from their crate's root, so the lint wouldn't have found
them anyway.

## 11. One check owns a safety rule; a parsed type can wait (2026-12-20)

**Found.** `ftll-opencode` checked "is this id safe as one segment of an OpenCode URL path" twice,
in `credentials.rs` and `providers.rs`, with the same five conditions written out in each.

**Source.** Alexis King, [Parse, don't validate](https://lexi-lambda.github.io/blog/2019/11/05/parse-don-t-validate/):
"`parseNonEmpty` gives the caller access to the information it learned, while `validateNonEmpty`
just throws it away", and "write functions on the data representation you *wish* you had, not the
data representation you are given."

**Took.** The rule lives once: `ids::is_segment`. A rule about what may reach a URL is a security
boundary, and two copies can drift apart silently. Each caller keeps its own error wording, so
nothing a user sees changes.

**Left.** A `Segment` newtype that only `is_segment` can build. Every caller checks an id and puts
it in a `format!` on the next line, so the type would carry the knowledge no further than the
check does today. If a checked id starts travelling between functions, make it a type then.

## 12. A doc comment is written for a reader new to the code (2026-12-21)

**Found.** 260 doc-comment lines in 174 files still named the wave unit that wrote them
("Auto-updates (U7):", "export (N3/S5)"), six days after P1 decided they should go.

**Source.** The rustdoc book, [How to write documentation](https://doc.rust-lang.org/rustdoc/how-to-write-documentation.html):
writing it "requires expertise in the subject but also writing to a novice perspective", and of the
first line, "Users should know whether this crate meets their use case after reading this line."

**Took.** Doc comments are for that reader, and a unit code tells them nothing: it names who built
the item, which `git log` keeps. They go from `///` and `//!`, and check 10 keeps them out. A plain
`//` line marking a unit's block in a shared enum keeps its code, since common.md uses it to stop
parallel units colliding.

**Left.** The book's per-item template (a summary line, detail, then a copyable example). Its
examples are doctests, and the prototype phase adds no tests.

## 13. Share the alphabet; keep each field's rules with the field (2026-12-22)

**Found.** 94 hand-written character checks in `native/`. Most differ on purpose (an extra `:`,
`/` or `@`, a length, a first character), but one alphabet, ASCII letters and digits with `.`, `_`
and `-`, was written out 16 times in five crates, in four spellings (`b"._-".contains`,
`matches!(b, b'.' | b'_' | b'-')`, reordered, over `bytes()` or `chars()`).

**Source.** The OWASP [Input Validation Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Input_Validation_Cheat_Sheet.html):
"Define what the application accepts and reject values outside those rules", and, among its
pitfalls, "Apply field-specific acceptance rules."

**Took.** Both halves. The alphabet is one function, `ftll_protocol::ids::is_plain`, so an allowlist
that guards file names and path parts can't drift in one copy. Each field's own limits (its length,
no leading `.` or `-`, no `..`) stay at the field, where a reader of that field looks for them.
Check 11 catches a new hand-written copy of that alphabet.

**Left.** Folding the other 78 checks into a configurable `is_name(text, extra, max)`. Their alphabets
differ, and a helper with a mode parameter for each is the wrong abstraction (PATTERNS 3).
