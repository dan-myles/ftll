# Workspace files

Paths below are relative to the Rust satellite source. Run disk operations on a blocking worker. Supply an open project directory and hold the per-path writer lock through save.

| Rust | Blood and remaining work |
| --- | --- |
| files/fsops.rs | path.blood and content.blood resolve from directory descriptors, cap reads and replace files atomically. |
| files/mod.rs | files.blood and content.blood cover listing, viewing, saving, missing paths and matches. Satellite core: scope, write receipts, locks and notifications. |
| files/grep.rs | grep.blood compiles queries and returns clipped lines and bounded batches. Cursor.poll yields after 200 rows or 50 ms between files. Satellite core: drop the cursor on cancellation. |
| files/index.rs | index.blood walks ignored trees and ranks matches. watch.blood rescans affected top-level subtrees on events or stamp changes, rebuilds on overflow or root ignore changes and offers index_worker for dedicated threads. |
| files/index/stamps.rs | index.blood records directory stamps and compares them on demand. Satellite core: scheduling. |
| files/editors.rs | editors.blood discovers installed editors and launches macOS editors by file identity and Linux tools through private aliases to held descriptors. Satellite core: retain EditorLease through the GUI handoff and close it on workspace teardown. A launcher that stays open beyond ten seconds returns a timeout. |
| attachments.rs | attachments.blood and content.blood check message budgets, resolve files and folders and keep skills and inline bytes. Absolute picker paths must resolve inside the held checkout. Only the relative suffix is opened through its descriptor. Satellite core: message and backend conversion. |
| artifacts.rs | content.blood reads a bounded artifact. Satellite core: ownership, publication and upload. |
