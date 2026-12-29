# Workspace files

Paths below are relative to the Rust satellite source. Run disk operations on a blocking worker. Supply an open project directory and hold the per-path writer lock through save.

| Rust | Blood and remaining work |
| --- | --- |
| files/fsops.rs | path.blood and content.blood resolve from directory descriptors, cap reads and replace files atomically. |
| files/mod.rs | files.blood and content.blood cover listing, viewing, saving, missing paths and matches. Satellite core: scope, write receipts, locks and notifications. |
| files/grep.rs | grep.blood compiles queries and returns clipped lines and bounded batches. Missing cancellation during search and incremental delivery. Satellite core: subscription lifetime and flush timer. |
| files/index.rs | index.blood walks ignored trees and ranks matches. Missing live watcher and incremental refresh. |
| files/index/stamps.rs | index.blood records directory stamps and compares them on demand. Satellite core: scheduling. |
| files/editors.rs | Missing editor discovery and confined external open. |
| attachments.rs | content.blood checks file bytes and message budgets. Missing directory, skill and inline resolution. Satellite core: message and backend conversion. |
| artifacts.rs | content.blood reads a bounded artifact. Satellite core: ownership, publication and upload. |
