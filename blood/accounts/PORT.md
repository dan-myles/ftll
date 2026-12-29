# Construct accounts

Register subject() and route credentials to handle_at(commander_directory, move work).
The host must reject queued requests before dispatch. The default handle uses
FTLL_DATA_DIR. Only pass a Caller obtained from the authenticated machine link
to snapshot, rotate and capture. Consume each snapshot with clear_push after
the immediate send. Never save a snapshot or a capture to retry it.

| Rust credentials | Blood | Remaining |
| --- | --- | --- |
| store.rs | credentials.blood, store.blood | push acknowledgements and last use |
| mod.rs | commands.blood, store.blood | live sign-in, local, import, provider checks, notifications, expiring display |
| vault.rs | commands.blood, sync.blood | replacement sign-in and failed refresh aggregation |
| push.rs | sync.blood | host link loop, acknowledgements, forget on revoke |
| usage.rs | missing | live usage requests |

The numeric version and scope checks run in the write transaction. The host
must bind a capture to the pending owner request and recheck the link before
sending. The raw request and protocol JSON decoder can still allocate copies
outside these packages. End-to-end erasure has not been verified.
