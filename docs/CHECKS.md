# Checks

Run `scripts/check.sh` from the root. It uses a temporary home, data directory
and file keychain. On macOS it checks the wire tags, runs Blood check, lint
and tests, builds both programs and verifies a local OpenCode reply on each
side of a service restart. On Linux it checks and tests the
headless packages. Both paths run the text checks.

For a narrower pass run `blood test ftll.gateway` or `scripts/blood-check.sh`.
The latter selects changes since the merge base with origin/main. Use
`--full` in CI or when that branch is unavailable. The pinned compiler
has no format command.

Run `scripts/ui-snaps.sh demo settings-tools` and inspect both themes in
`.snaps/`. For native input and accessibility, use the
[Mac checklist](../blood/desktop/README.md). A snapshot cannot verify focus,
VoiceOver, system dialogs or the menu bar.

For a release, follow [the rehearsal](../scripts/blood-release/README.md).
Keep the original signed archives outside the checkout. Never move an Apple
system executable into a fixture. macOS may reject its relocated signature
and stall system-wide program launches. Use a script or a Blood build.

Run `task check:web` for the separate website.
