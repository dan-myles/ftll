# Catalog and Executor

Keep a single runtime for the listener. Authenticate a surviving Executor
only after its executable, listening PID and loopback URL match. Signal only
children this process owns. Executor keeps its own keys.json. Exclude that
private directory from backups.

Require TLS outside loopback. Resolve secret scope on every call. Buffer
credential-bearing messages until they can be scrubbed. Two clients can
reuse one JSON-RPC ID. Match replies to the pending caller and discard
late replies. Forwarding a bare cancellation ID could cancel someone else's
call. Sweep idle processes every 30 seconds and retire them after 15 minutes.

The gateway seals a copy of every live URL token. Backups substitute a vault
reference in memory before writing SQLite pages. Allow memory for the full
Construct database. A restore needs its matching vault and one startup to
rebuild the URLs. See the [rollback guide](../../scripts/blood-release/README.md#rollback-limits).
