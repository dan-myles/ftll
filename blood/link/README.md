# Keeping a paired machine connected

For a paired app or satellite, call `Reconnect.machine` on its connection
task. Keep the machine key and the device token in the caller's existing
private store. Use `MachineKey.from_seed(move seed)` for a 32-byte Ed25519 seed. Pass the saved `IrohTarget`, the local `MachineKey`, a
`Hello` with the device credential and the task's cancellation token.
Use `std.sys.Host`, `std.tasks.PoolTasks`, `std.os.Libc` and
`ftll.link.OpenSsl`. The package dependency needs `allow_ffi: true`.

```blood
let state = ftll.link.Reconnect.new<u64>()
state.machine(target,key,hello,token,resume,turn,cursor,status,route)?
```

- `resume(mut link, stream, conn, welcome, saved)` runs after authentication
  and path negotiation. Restore subscriptions or the satellite feed from
  the last committed cursor. Return a result with a link error on failure.
- `turn(mut link, stream, conn)` drives a bounded batch of application work.
  Use `link.poll_frame` and `link.flush_ready` on the control stream.
  Drive independent lanes through `conn.poll_stream`, `PendingLane` and
  `LaneStream`. Return `.Ok(0)` for immediate work or `.Ok(until)` with
  the earliest absolute monotonic deadline in nanoseconds. Return a link
  error on disconnect. Keep the turn nonblocking so the driver can service
  timers and detect a wake or an interface change.
- `cursor()` returns the last committed position when a connection ends.
  Keep application state outside the connection. Never replay a submitted
  mutation on reconnect unless its application protocol makes that safe.
- `status` receives connection attempts, welcome, retry delay and stop.
  `route` receives the initial path and authenticated changes. Direct and
  relayed packets share a QUIC connection throughout a path upgrade.

A refused credential or identity mismatch stops the loop. Pending approval
retries. For initial pairing use `IrohTarget.run_paths` with the code hash
from `relay_token` only for a commander relay. Never send it to a public
relay. A custom dispatcher taking over after `Paths.upgrade` can use
`Link.take_partial` to preserve an incomplete prefix or body. A regular
`Link` retains these bytes automatically.

For TCP, pinned TLS or local streams use `Reconnect.run`. See
[the port inventory](PORT.md) for the wire format, limits and verification.

## Accepted connections

Call `host.slot_metrics(bridge, slot)` to read the current route and RTT for
an admitted slot. `host.metrics(slot)` covers TCP, TLS and SSH child sockets.
`bridge.metrics(slot)` covers QUIC. Missing sessions return `.None`.
Both `rtt_us` and `rtt_ms` are optional until a matching keepalive response
or a verified direct path measurement arrives. A route change discards
the old sample. Use the route for display only. Authentication still checks
the transport, credentials and peer key independently.
