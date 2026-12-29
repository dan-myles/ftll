# Construct setup

- setup/store.rs → subject.blood and progress.blood. Save strips client paths and timestamps. State looks for existing projects in the mirrors when progress is missing.
- setup/mod.rs → command.blood. handle(work,live) routes diagnostics and fixes to the selected satellite with the original request id. Apply serializes writes with a file lock. Import.begin/end delimit and wipe the private scan. Import.scan must read the user's own home sources and return only display metadata. Import.item returns a config item with staged skill blobs. Import.secret returns the selected value separately. Apply scans afresh, filters the selection and uses ftll.loadouts to store secrets, catalog servers, update by revision and assign globally.
- The CLI host uses ftll.imports.serve_setup(cache,dir,machine,move work,link). This supplies the request-local scanner and clears private values on exit. The host caches the last preview and invalidates it when inputs change. Apply always scans again. The scanner test uses temporary sources, SQLite and synthetic credentials.

A disposable ftll up run saved setup progress over the owner RPC and read it back after restart.
