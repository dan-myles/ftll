# Slop sentinel: state

The cursor for S1's routine (see [README.md](README.md)). Each run reads it, works from it, and moves it
in the same pull request as its log entry.

## Cursor

| | |
| --- | --- |
| Last run | 2026-12-22 (run 12) |
| Main reviewed up to | `5b9b660d1` |
| This run's deep area | `native/crates/ftll-protocol` |
| Next deep area | `native/crates/ftll-provision` |

## Rotation

One deep area per run, in this order, then round again:

1. `native/crates/ftll-backend`
2. `native/crates/ftll-blobs`
3. `native/crates/ftll-canvas`
4. `native/crates/ftll-chart`
5. `native/crates/ftll-client`
6. `native/crates/ftll-commander`
7. `native/crates/ftll-design`
8. `native/crates/ftll-keychain`
9. `native/crates/ftll-link`
10. `native/crates/ftll-mcp`
11. `native/crates/ftll-opencode`
12. `native/crates/ftll-otlp`
13. `native/crates/ftll-protocol`
14. `native/crates/ftll-provision`
15. `native/crates/ftll-release`
16. `native/crates/ftll-satellite`
17. `native/crates/ftll-secrets`
18. `native/crates/ftll-store`
19. `native/crates/ftll-testkit`
20. `native/crates/ftll-ui`
21. `native/crates/ftll-video`, `ftll-visual`, `ftll-webview`
22. `native/apps/cli`, `native/apps/desktop`
23. `web/`
24. `docs/`

A crate added since the list was written goes in at its alphabetical place.

## Tools

| Tool | What for | How |
| --- | --- | --- |
| `cargo machete` 0.10.1 | unused dependencies | CI job `native-deps`; `task lint:native-deps` |
| clippy pedantic | report only, never a gate | `cargo clippy --workspace --all-targets -- -W clippy::pedantic` |
| knip, jscpd | web/ dead code and copies | already in CI (`task lint:web`) |
| jscpd 5.4.3 | copied Rust, 0.6% ratchet | check 4 of `scripts/slop-check.sh` |
| `#[expect]` sweep | stale lint suppressions | every `#[allow]` as `#[expect]` for one clippy run, in a scratch worktree |
| `wc -l`, grep | size outliers, stale names, em dashes | by hand |
| unused `pub fn`, `const`, `static` | dead code rustc counts as API | check 9 of `scripts/slop-check.sh` |
| `deslop-ui`, `unslop` skills | UI snapshots and copy | over each run's changed screens and docs |
