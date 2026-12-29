# Workspace files

Paths below are relative to the Rust satellite source. Run disk operations on a blocking worker. Supply an open project directory and hold the per-path writer lock through save.

| Rust | Blood and remaining work |
| --- | --- |
| files/fsops.rs | path.blood and content.blood resolve from directory descriptors, cap reads and replace files atomically. |
| files/mod.rs | files.blood and content.blood cover listing, viewing, saving, missing paths and matches. Satellite core: scope, write receipts, locks and notifications. |
| files/grep.rs | grep.blood compiles queries and returns clipped lines and bounded batches. Missing cancellation during search and incremental delivery. Satellite core: subscription lifetime and flush timer. |
| files/index.rs | index.blood walks ignored trees and ranks matches. watch.blood rebuilds on events, overflow or stamp changes and offers index_worker for dedicated threads. Missing incremental subtree refresh. |
| files/index/stamps.rs | index.blood records directory stamps and compares them on demand. Satellite core: scheduling. |
| files/editors.rs | editors.blood discovers installed editors. Missing confined external open. |
| attachments.rs | attachments.blood and content.blood check message budgets, resolve files and folders and keep skills and inline bytes. Absolute paths are refused. Satellite core: message and backend conversion. |
| artifacts.rs | content.blood reads a bounded artifact. Satellite core: ownership, publication and upload. |
