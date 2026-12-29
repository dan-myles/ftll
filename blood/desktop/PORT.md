# Desktop host coverage

Paths are relative to native/apps/desktop. Partial and missing entries block cutover.

| Rust | Blood | Status |
|---|---|---|
| src/main.rs | main.blood, windows.blood, mac.blood | Partial. Scripted scenes, snapshots and macOS integration. Live client in live.blood. Launch configuration and live settings incomplete. |
| src/speech.rs | | Missing. Dictation and read aloud. |
| src/studio.rs | | Missing. Artifact Studio host. |
| Cargo.toml | package.blood | Partial |
| bundle/Info.plist | | Missing |
| assets/AppIcon.icns, assets/BetaIcon.icns, assets/README.md | | Missing |
