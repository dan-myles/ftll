# Construct setup

- setup/store.rs → subject.blood and progress.blood. Save strips client paths and timestamps. State looks for existing projects in the mirrors when progress is missing.
- setup/mod.rs → command.blood. handle(work,live) routes diagnostics and fixes to the selected satellite with the original request id. Import.begin/end must serialize imports and wipe their private scan. Import.scan must read the user's own home sources and return only display metadata. Import.item returns a config item with staged skill blobs. Import.secret returns the selected value separately. Apply scans afresh, filters the selection and uses ftll.loadouts to store secrets, catalog servers, update by revision and assign globally.
- Register ftll.imports.serve_setup(dir,machine,move work,link) in the CLI host. This supplies the request-local scanner and clears private values on exit. No metadata cache yet. The scanner test uses temporary sources, SQLite and synthetic credentials.
