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

For TCP, pinned TLS or local streams use `Reconnect.run`. Keep the same
write buffer until OpenSSL reports progress. Poll until Wait, flush after
each dispatch and wake on the earliest deadline. Request handlers run
synchronously. Move blocking work off the reader and reply explicitly.

Keep the relay alive during direct path negotiation. Without fresh proof
of the direct route for two seconds the link falls back to the relay.
Only explicit n0 mode uses the public n0 hosts. Publish the home relay
on connection and every five minutes while connected.

## Accepted connections

Call `host.slot_metrics(bridge, slot)` to read the current route and RTT for
an admitted slot. `host.metrics(slot)` covers TCP, TLS and SSH child sockets.
`bridge.metrics(slot)` covers QUIC. Missing sessions return `.None`.
Both `rtt_us` and `rtt_ms` are optional until a matching keepalive response
or a verified direct path measurement arrives. A route change discards
the old sample. Use the route for display only. Authentication still checks
the transport, credentials and peer key independently.

## Compatibility and limits

The stock Blood QUIC client failed against iroh 1.6 with TLS alert 296
(`IncorrectCertificateTypeExtension`). OpenSSL 4 supplies TLS 1.3, RFC 7250
raw Ed25519 public keys, signatures and QUIC with ALPN `ftll/1`. The two C
files bridge OpenSSL callbacks, macros and DER pointers.

## Static OpenSSL

The archives in `vendor` are OpenSSL 4.1.1, Apache-2.0 (see
[vendor/LICENSE.txt](vendor/LICENSE.txt)). The official
[release tarball](https://github.com/openssl/openssl/releases/download/openssl-4.1.1/openssl-4.1.1.tar.gz)
has SHA-256 `cb6a1080edd2f71fd0cf785d57df479fe67998aa166151f407cb50e50db8fc62`,
checked against the publisher's release digest before extraction. Run
`blood/link/rebuild-openssl.sh` on Apple Silicon with Xcode tools, make,
Perl and Zig. It builds static TLS 1.3 and QUIC for macOS arm64 (15.0)
and Linux GNU x86_64 and aarch64. It copies the public headers needed by
the two shims and checks their configuration against each target.
The script applies `qad.patch` for iroh's address discovery extension on dedicated
client and relay connections. Review that patch against the new release on every rebuild.
Ordinary QUIC connections reject observed-address frames as before.
For a security update, change the version and independently verified
release digest in that script, rebuild all three targets, review header and
configuration changes, update this record, run the tests and relink every
shipped binary. Check `otool -L` or `readelf -d` for dynamic dependencies.

Public TLS uses the macOS Keychain system anchors or a Linux system CA
bundle. No loaded roots is an error. From this directory, run the trust
test on macOS with the following commands.

```sh
cc -mmacosx-version-min=15.0 -Ivendor/include tests/roots.c quic.c \
  -Lvendor/macos -lftllssl -lftllcrypto -framework Security -framework CoreFoundation -o /tmp/ftll-roots-test
/tmp/ftll-roots-test
```

On Linux use the matching vendor directory and omit the framework and
deployment flags. For the Blood tests, run `scripts/blood-linux.sh test blood/link`
from the repository root to select the native archives for LLD on x86_64
and arm64. The C test uses an in-memory trust store to check a valid
certificate and specific failures for untrusted, wrong-host and expired
certificates.

Flush lane acceptance before waiting for credit. Preserve the pending lane
across waits and consume incoming bytes to return credit. When capturing
diagnostics from a child, drain stderr concurrently. Signal the reader to
stop before joining it and close the stream before closing the child.
The relay allocates at most 4,096 peer sockets on demand. Idle routes
expire after 40 seconds. A private relay pins the Construct key. Public
relays check system trust and hostname. The inner QUIC session authenticates
both peers independently.
