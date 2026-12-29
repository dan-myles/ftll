# Desktop host coverage

Paths are relative to native/apps/desktop. Partial and missing entries block cutover.

| Rust | Blood | Status |
|---|---|---|
| src/main.rs | main.blood, windows.blood, mac.blood | Partial. Scripted scenes, snapshots and macOS integration. Live client in live.blood. prompt_store.blood checkpoints ordinary drafts through the client worker by confirmed log and thread or new project. The worker probe covered concurrent windows, switching copies, restart, attachments, quote, local transcript and peer isolation. A temporary signed desktop bundle against a Rust server closed the last window immediately after an edit. Relaunching and selecting the same thread recovered the draft. The probe drove desktop actions directly. Restoring all open windows and tabs remains separate. Device settings and onboarding use preferences.blood, roles.blood and setup_art.blood. The launch background uses design.sand, tour links use still frames. Nearby approval uses client.ask_confirmed. The desktop confirmation path still needs a live paired-device check. Reviewed role changes retire all session workers before relaunch. This Mac survey and removal use this_mac.blood. Disconnect checks the reviewed remote name, stops the session, and asks the client to forget the saved pairing. Backup export uses the native Save panel and rechecks the archive and permissions before transfer. Role change, removal, disconnect and live backup export are untested. |
| src/speech.rs | speech.blood, mac.blood, ../ui/voice.blood | Partial. Native read aloud, speed, pause, stop and Start Dictation menu action. Audible playback and microphone input need integration verification. |
| src/studio.rs | studio.blood, mac.blood, ../webview | Partial. A native WebKit view per window with document-scoped messages, font files and teardown. Verified the scripted board in a signed app. No native content in headless snaps. Live store writes and custom background still need verification. |
| Cargo.toml | package.blood | Partial |
| bundle/Info.plist | ../../scripts/blood-release/Info.plist | Packaged with the release version |
| assets/AppIcon.icns, assets/BetaIcon.icns, assets/README.md | ../../scripts/blood-release/AppIcon.icns | Release icon packaged. Beta icon and regeneration instructions pending. |

## Background text insertion

With the thread or Construct prompt focused, background automation typing
`Please reply with Orchard.` produced `Ph`. Foreground delivery at zero delay
kept the whole sentence. A temporary desktop probe fed `Please reply wit` and
`h Orchard.` to each prompt as two Text events through ftll.ui.update. Both
retained the full sentence.

Blood 0.0.26 pkg/ui/mac/shell_mac.m uses first_scalar(e.characters) for a
printable keydown that bypasses or falls through interpretKeyEvents. A single
raw keydown containing `ab` therefore emits only `a`. Two chunks split at 16
characters would explain the observed result. The insertText commit queue and
pkg/ui/step.blood CommitText route preserve the whole string. Rune's pinned
winit macOS event.rs also retains the printable string. Confirm the actual
event split and IME route on a logged-in Mac before attributing this to the
host. No live Rune comparison was possible at the login screen.
