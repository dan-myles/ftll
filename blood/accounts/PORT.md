# Construct accounts

Register subject(). Keep session() for the listener lifetime, defer close(move state)
and route credentials to serve(state, commander_directory, move work, live).
The host rejects delayed requests and authenticates the satellite generation.
Only use the registered feed's identity with snapshot, rotate and capture.
Consume each snapshot with clear_push. Never save a snapshot or capture to retry it.

| Rust credentials | Blood | Remaining |
| --- | --- | --- |
| store.rs | credentials.blood, store.blood, live.blood | |
| mod.rs | commands.blood, store.blood, live.blood, attempts.blood | alerts(db) registered by ftll.swarm |
| vault.rs | commands.blood, sync.blood, uplink.blood | |
| push.rs | sync.blood, live.blood | retry.blood handles failed deliveries. Scope removal verified on two local satellites |
| usage.rs | uplink.blood | requests are sequential within the time limit |

An unsolicited login is refused, including a pending login lost on restart.
Identity, version and scope are checked before accepting a refresh. The command confirms the saved edit. Delivery is asynchronous and the
account list shows pending machines. An offline machine can keep a copy
until it reconnects. Provider failures return generic errors.
The reference CLI signed in through provider.blood on two Blood satellites with local OpenCode stand-ins. Both converged after different refreshes at one version. Real provider sign-in,
end-to-end erasure of decoder copies and crash reporting remain unverified.
