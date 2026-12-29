# Satellite core

Use namespace ftll.satellite. T3 owns transfer.blood and the other machine
modules in separate files, with a separate PORT-machine.md. Supply
transfer_subject() returning ftll.store.Subject to open_store(dir, transfer_subject()).
Call on a blocking worker under ftll.store.Sqlite and std.sys.Random.
The caller holds the data directory lock and closes the returned database.
T3 implements the MachineServices layer from machine.blood in separate files.
The dispatcher sets MachineCall.peer from the link. prepare_machine authorizes
the call before the worker runs MachineServices.prepare. Return the typed reply
and events in MachineResult. Use the request ID for durable external work.
MachineServices.commit receives a borrowed database in the state owner's
transaction for short checks and writes only. The core appends the events and
receipt in that transaction. Never perform network or process work in commit.
Unsupported calls fail with RpcError. T3 may extend MachineResult with optional
typed data for transfer landing when needed.

| Rust satellite | Blood |
| --- | --- |
| src/store/schema.rs | schema.blood, schema_tests.blood |
| src/store/mod.rs | store.blood handles transactions, receipts, bindings and slots. Missing relocation and clone completion. |
| src/store/tests.rs | store_tests.blood exercises legacy search migration, receipts and restart. |
| src/store/messages.rs | store.blood reads backend message references. |
| src/store/prs.rs | prs.blood |
| src/store/composer.rs | composer.blood and outbox.blood handle projections, queue tickets, attachment storage and prompt reads. Missing delivery reconciliation. |
| src/approvals/policy.rs | policy.blood, policy_tests.blood |
| src/approvals/managed.rs | managed.blood and policy_tests.blood |
| src/approvals/project_config.rs | managed.blood checks ancestors and trust before dispatch. |
| src/projects.rs | projects.blood |
| src/threads.rs | threads.blood |
| src/queue.rs | threads.blood |
| src/orchestrator.rs | orchestrator.blood, events.blood and recovery.blood. Missing worker loop, lost periods and independent runs. |
| src/orchestrator/slots.rs | admission.blood reads the next durable ticket. Missing drain scheduling. |
| src/orchestrator/composer.rs | admission.blood commits new messages. Missing retries, send now, queue commands and slash commands. |
| src/approvals/mod.rs | approvals.blood handles policy admission, answer limits, update holds and status. Missing response workers. |
| src/orchestrator/import.rs | import.blood |
| src/server/mod.rs | handshake.blood accepts loopback clients. Missing dispatch and lifecycle. |
| src/server/subscriptions.rs | subscriptions.blood reads snapshots, resumes cursors and pages the log. Missing live worker scheduling. |
| tests/it/handshake.rs | handshake_tests.blood uses connected sockets for role and legacy refusals. |

A Rust satellite on an ephemeral loopback port created a project and imported
a user message and reply. Subscription.start read the resulting database.
Both complete notifications matched the Rust JSON at sequence 7, including
the import notice and session boundary.

Missing all other core modules and live interoperability checks.
needs ftll.link: a deadline on Link.next_frame that preserves partial frames
and lets the dispatch worker service outbound events and heartbeat timers.

needs ftll.opencode: a public State constructor taking normal and optional
restricted clients. Blood rejects the struct literal outside the package
because restricted_pid, syncing, dirty and ids are private.
