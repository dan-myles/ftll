# Protocol port

| Rust source | Blood source | Coverage |
|---|---|---|
| src/lib.rs | lib.blood, wire.blood | Version, line codec and byte count. Millis uses i64. |
| src/ids.rs | ids.blood | Typed scalar IDs, Seq and is_plain. Read the value field directly. |
| src/link.rs | link.blood | Handshake, version refusals, frame limits and KIND_ constants. |
| src/lane.rs | lane.blood | Lane tickets, transfer limits and validated blob IDs. |
| src/model.rs | model.blood | Turn items, approvals, permissions, outcomes and statuses. Project, Thread and Run included. |
| src/composer.rs | composer.blood | Attachment codecs, delivery, model and usage records. Queue records and event folding included. |
| src/event.rs | event.blood | Event records and routing for all core and subject events. |
| src/command.rs | command.blood | Core payloads and subject dispatch for commands and replies. |
| src/rpc.rs | rpc.blood, model.blood | Requests, errors and streamed events. ClientRequest, all subscriptions, thread, shell and queue snapshots. Fleet and hub snapshots included. |
| src/sidebar.rs | sidebar.blood | Placement, status, naming and search records. |
| src/transcript.rs | transcript.blood | Imported messages and validation. |
| src/git.rs | git.blood | Workspace validation, status, branch, diff, commit, push and pull request types and actions. |
| src/terminal.rs | terminal.blood | Terminal identifiers, sizes, status, incremental binary codec and split tests. |
| src/scene.rs | scene.blood | Stage and viewer messages, limits and incremental lane decoding. |
| src/files.rs | files.blood | File scopes, citations, search, editor commands and replies. |
| src/usage.rs | usage.blood | Price validation, daily usage, spend and cost calculation. |
| src/visual.rs | visual.blood | Visual sources, limits, commands and replies. |
| src/transfer.rs | transfer.blood | Moves, progress, commands, replies and events. |
| src/thread.rs | thread.blood | Thread snapshot and legacy approval defaults. |
| src/queue/decision.rs | decision.blood | Decision cards, evidence and validation. |
| src/queue.rs | queue.blood | Queue entries, briefs, answers and commands. Queue snapshot and notification rules included. Includes the hub notice event. |
| src/tool.rs | tool.blood | Tool calls, uploads, questions, results and events. |
| src/update.rs | update.blood | Release targets, progress, retries, logs and rollback limits. |
| src/pulls.rs | pulls.blood, git.blood | Pull requests, flattened actions and validation. |
| src/issues.rs | issues.blood | Issue views, flattened actions and validation. |
| src/shell.rs | shell.blood | Shell snapshot and legacy defaults. |
| src/repo.rs | repo.blood | Script, clone and restore messages, names and URLs. Config parsing and routing included. |
| src/repos.rs | repos.blood | Repository keys and branches. Clone, publish and review messages. |
| src/build.rs | build.blood | Build messages, environment and path validation, label requirements and artifact limits. |
| tests/it/main.rs | dropped | Blood discovers test blocks without a module registry. |
| tests/it/approvals.rs | model.blood, event.blood, thread.blood, shell.blood | Legacy approval fields and defaults. |
| tests/it/wire.rs | request_serde_tests.blood, command_serde_tests.blood | All request variants and nested commands. scripts/blood-check.sh checks field names for tag collisions. |

The four `*_serde_tests.blood` files use JSON serialized by the reference
Rust crate with synthetic data. They compare the encoded bytes after decoding
146 commands, 90 replies, 55 events and 24 requests. These counts include
the core and subject variants owned here. Construct subjects have their
own coverage in [PORT-construct.md](PORT-construct.md).
