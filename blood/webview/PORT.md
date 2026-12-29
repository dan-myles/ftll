# ftll-webview

| Rust | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| src/lib.rs | page.blood, page_tests.blood |
| src/mac.rs | studio.blood, runtime.blood, delegate.blood |
| tests/it/main.rs | examples/probe.blood |

Desktop Studio and the hub artifact Studio still use this view. Only mount
it for an explicitly opened interactive artifact. Static previews use
ftll.visual. Provide WebKit on the AppKit main thread and call open with
the host NSView, its bounds and a Page. Keep the linear Studio on that
thread. Call receive to drain its bounded inbox, post for JSON replies,
load to replace the document and close on removal. The trusted bridge
must target window.webkit.messageHandlers.ipc. The host owns its source
and checks each operation. The page cannot supply its own policy.

The macOS probe (ftll.webview.probe.main) uses the reference board, bridge and sandbox probes. It
checks nine denials, opaque origin, theme, store and replacement. It omits
the permissive external network control. Desktop studio.blood supplies the native
slot and bridge. The window loop polls while mounted and drains up to 32
messages per turn. There is no
non-macOS implementation or custom background yet.
