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

## Multiline text input

Background typing of `Please reply with Orchard.` produced `Ph`. In Blood
0.0.26, pkg/ui/slab/field.blood activates the native IME for single-line
fields only. Without it, pkg/ui/mac/shell_mac.m takes first_scalar from
each printable keydown. Two chunks split at 16 characters explain the
reported result, though the original event boundaries were not traced.

input_method.blood publishes the focused multiline field's caret and UTF-16
selection through Window.set_ime_cursor. AppKit handles printable keys and
composition before Blood's raw fallback. Named keys retain their shortcuts
outside composition. A temporary headless Runner probe covered focus, blur,
a single ab🙂cd commit, UTF-16 position 6, Japanese preedit excluded from
the saved prompt, Return while composing, commit, newline, undo, arrows,
Return, Command-Return, Escape on @ and /, and Tab completion.

Live dictation, dead keys, emoji and candidate windows still need a logged-in
Mac. The pinned host ignores replacementRange on both setMarkedText and
insertText. Corrections targeting earlier text can append instead. FTLL
registers a process-only key repeat preference to avoid duplicate accents.

## Native Mac checks

The desktop registers the URL delegate before the runner opens a window. A temporary
scripted client checked deferred navigation, unknown threads, malformed prompts, review,
cancel, opening an unsent draft and cancelling pairing. It also checked changes to menu
shortcuts, title updates, repeat events, spelling ranges and undo. A headless scene
checked actual focus after F6 and Shift-F6 across all four visible regions. Headless captures cover prompt-review and focus-transcript in light and dark.

With a disposable profile and a separate test bundle, check cold and warm URL delivery,
the focused window’s menus, Quit and held ⌘Q, changing System appearance and the Window
menu title. Check spelling suggestions in composer prose and exclusion of code spans.
Leave Learn Spelling for a word the user wants to keep. Verify focus and announcements
in a VoiceOver session. No default handler, dictionary or accessibility setting changes
are required for the scripted checks.
