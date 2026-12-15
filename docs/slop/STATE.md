# Slop sentinel: state

The cursor for S1's routine (see [README.md](README.md)). Each run reads it, works from it, and moves it
in the same pull request as its log entry.

## Cursor

| | |
| --- | --- |
| Last run | 2026-12-15 (run 1) |
| Main reviewed up to | `661c6215e` (#20). #10, #13 and #17 landed during the run; run 2 starts with them |
| This run's deep area | the whole workspace, once: dependencies and the retired `ftlld` name |
| Next deep area | `native/crates/ftll-backend` |

## Rotation

One deep area per run, in this order, then round again:

1. `native/crates/ftll-backend`
2. `native/crates/ftll-chart`
3. `native/crates/ftll-client`
4. `native/crates/ftll-commander`
5. `native/crates/ftll-design`
6. `native/crates/ftll-keychain`
7. `native/crates/ftll-link`
8. `native/crates/ftll-mcp`
9. `native/crates/ftll-opencode`
10. `native/crates/ftll-otlp`
11. `native/crates/ftll-protocol`
12. `native/crates/ftll-provision`
13. `native/crates/ftll-release`
14. `native/crates/ftll-satellite`
15. `native/crates/ftll-secrets`
16. `native/crates/ftll-store`
17. `native/crates/ftll-testkit`
18. `native/crates/ftll-ui`
19. `native/crates/ftll-video`, `ftll-visual`, `ftll-webview`
20. `native/apps/cli`, `native/apps/desktop`
21. `web/`
22. `docs/`

A crate added since the list was written goes in at its alphabetical place.

## Tools

| Tool | What for | How |
| --- | --- | --- |
| `cargo machete` 0.10.1 | unused dependencies | CI job `native-deps`; `task lint:native-deps` |
| clippy pedantic | report only, never a gate | `cargo clippy --workspace --all-targets -- -W clippy::pedantic` |
| knip, jscpd | web/ dead code and copies | already in CI (`task lint:web`) |
| `wc -l`, grep | size outliers, stale names, em dashes | by hand |
| `deslop-ui`, `unslop` skills | UI snapshots and copy | over each run's changed screens and docs |
