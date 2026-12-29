# ftll-link

The public namespace is `ftll.link`. Grant the dependency `allow_ffi: true`.
Use `std.sys.Host`, `std.os.Libc` and `ftll.link.OpenSsl` at the program root.
The relay dialer and reconnect loop also use `std.tasks.PoolTasks`. Child
processes use `std.sys.ProcSys`.

| Rust | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| src/lib.rs | Package namespace, no re-export file needed |
| src/build.rs | build.blood |
| src/error.rs | transport.blood, frame.blood, join.blood |
| src/frame.rs | frame.blood, frame_tests.blood |
| src/handshake.rs | handshake.blood, behavior_tests.blood |
| src/iroh.rs | quic.blood, quic_host.blood, quic.c, relay.blood, relay_host.blood, qad.blood, path.blood, pkarr.blood, tls.blood, quic_tests.blood, relay_tests.blood |
| src/lane.rs | lane.blood, lane_tests.blood, quic.blood, uplink.blood |
| src/link.rs | link.blood, readiness.blood, behavior_tests.blood. The caller drives dispatch |
| src/machine.rs | machine.blood |
| src/nearby.rs | nearby.blood, mdns.blood, mdns_tests.blood |
| src/pairing.rs | pairing.blood, join.blood, pairing_tests.blood |
| src/reconnect.rs | reconnect.blood |
| src/rng.rs | reconnect.blood uses std.sys.Random and ftll.retry |
| src/stdio.rs | stdio.blood, transport.blood |
| src/tls.rs | tls.blood, openssl.c, tls_tests.blood, tests/roots.c, rebuild-openssl.sh. The construct peeks at the first byte in its listen.blood |
| src/traffic.rs | traffic.blood, metrics.blood, host.blood, quic_host.blood |
| src/transport.rs | transport.blood, quic.blood |
| tests/it/main.rs | Blood discovers package tests |
| tests/it/behavior.rs | behavior_tests.blood |
| tests/support/mod.rs | behavior_tests.blood uses memory_pair and raw Stream methods |

## Callers

- Keep each descriptor live through stream close. Use `Endpoint.connect` or
  `connect`, then `Stream.socket`, `Stream.client_tls` or `Stream.server_tls`.
  Use `Pin.exact` with the saved fingerprint. Reserve `Pin.learn` for initial
  pairing and verify the comparison words before trusting the learned pin.
- For `Reconnect.run`, return a stream that owns the new socket with
  `Stream.take_tls` or `Stream.take`. The retry loop closes it after each attempt.
  Cancellation is cooperative during callbacks and blocking I/O.
- Use `Stream.dial` or `Stream.accept`, then `Link.new` with the negotiated
  limits. Drive `next_frame` to handle keepalives, timeouts, replies and
  incoming requests. Answer requests explicitly. Dispatch and writes run
  synchronously, so keep work that can block off the reader. There is no
  automatic reply when the caller discards a request.
- For a readiness loop, call `link.queue_writes()` before the first write.
  Drain `link.poll_frame(stream)` until it returns `Wait`. After every
  dispatch or application write call `link.flush_ready(stream)`. Combine
  the returned descriptor interests and wake at the earliest absolute
  deadline in nanoseconds. Retry on readiness or timeout. Raw streams
  expose `try_read` and `try_write` with the same contract. Retain the same
  write buffer until OpenSSL reports progress.
- Use `Handshake.start` and `poll_dial`, or `Handshake.listen` and
  `poll_accept`, for incremental FTLL admission. To open a QUIC lane,
  use `Quic.poll_stream`, then `LaneStream.start` on the ticket holder
  and `PendingLane.new`, `poll`, `finish` on the offerer. Flush the
  acceptance before waiting for credit. For an established
  `LaneStream`, use `poll_frame`, `queue` and `flush_ready`. Preserve the
  state across waits, and close on error. Reconnect backoff listens to
  its cancellation token. Dial and serve callbacks own their I/O deadlines.
- Use `memory_pair` for two local endpoints or `memory_listener` and its
  sink for repeated dials. `Stream.stdio` uses this process's standard
  descriptors. `CommandDialer.dial` starts a child. If capturing stderr,
  run `said(child.diagnostics(), stop)` concurrently and signal the flag
  before joining. Close the stream before closing the child.
- For QUIC, use `MachineKey.load_or_create`, then `IrohTarget.run` or
  `Quic.dial` and `QuicListener.accept`. Check the proven peer in the
  admission callback. Open the control stream with `conn.stream(false)`
  on the dialer and `conn.stream(true)` on the acceptor. The ticket holder
  calls `accept_ticket`, the offerer calls `incoming_lane`. Use `LaneStream`
  for that lane only. Consume received bytes to return credit.
- `IrohTarget.run` tries direct addresses first. For the commander's relay
  it pins the TLS certificate to the commander's Ed25519 key. A public
  relay uses the system trust roots and hostname verification. Only the
  explicit n0 mode selects n0 hosts. A receiving peer can use `Relay.open`
  and `Relay.serve` with one loopback QUIC listener. The system poller watches a configurable
  pool of up to 4,096 peer sockets allocated on demand. Idle routes expire after 40 seconds.
  A local iroh relay carried six Blood peers through one authenticated
  connection. With one stalled after QUIC authentication, five concurrent
  dialers each completed the FTLL handshake and a distinct 64 KiB echo.
  The construct now uses QuicHost for concurrent admission. Twenty Rust
  clients paired concurrently through RelayHost and got machine.list.
  A silent connection did not block another handshake.
  Only QUIC packets cross the relay. The inner handshake independently
  authenticates both peers. `MachineKey.relay_identity` and
  `Stream.relay_server` provide TLS for the construct's relay server.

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

## Routes and discovery

Use `IrohTarget.run_paths` for mobile dialing. On the receiving side call
`Paths.open`, `paths.candidates` and then `Relay.serve_paths` on a dedicated
task, with the same configured peer limit. Keep the paths and QUIC listener
alive until their tasks finish. The dialer and acceptor call
`paths.upgrade(stream, mut link, candidates)` once immediately after FTLL
admission on a relayed connection, before starting queued I/O. Candidates
are local IPv4 interfaces plus the mapped address discovered on the same
UDP socket via iroh QAD. The relay must prove its key or public TLS identity.
A failed discovery omits that candidate. The optional frame is ignored by
Rust 1.6 peers, which stay on the original route. Direct QUIC also accepts
IPv6. The Blood path upgrade currently uses IPv4.

Both endpoints send signed challenges bound to the two fresh session
nonces and verify the signed responses against the authenticated peer key.
The pump changes the path of encrypted datagrams under one QUIC session.
QUIC handles loss, ordering and duplicates. Two seconds without a fresh
proof returns the route to the relay. Drain `paths.change()` for path
changes and use `link.traffic.rtt_us` for live ping RTT. Check
`NetworkWatch.changed` on the host timer and restart the connection
scope with fresh candidates and the saved reconnect cursor after interface
changes or wake. The watch uses the interface list and elapsed time,
so it also treats a long scheduling pause as a wake.

A local Rust iroh relay reported the correct mapped address and a wrong
pin was rejected. Two Blood processes on one Mac used distinct UDP
translation proxies with independent port mappings. Inbound traffic
required outbound probes from both sides. QAD went through the proxies.
After the relayed handshake the endpoints went direct. At 800 of 1,600
64 KiB chunks the proxies dropped all direct traffic. The receiver saw
relay fallback at chunk index 803 and verified all 100 MiB in order.
A second successful run used the nonblocking lane setup and I/O APIs.
This exercised port translation and filtering on one host, without a
physical network switch, actual suspend or separate WAN routers.

For n0, call `MachineKey.publish_n0` with the active home relay on
connection and every five minutes from a separate task. This signs only
the home relay with the machine key. `IrohTarget.run` resolves the signed
DNS packet over n0's HTTPS pkarr endpoint and tries the advertised n0
relay first. Rust iroh-dns 1.6 verified and parsed a Blood packet and
Blood verified the Rust response locally. A single throwaway identity
connected to n0's US East relay, published and resolved its record.
The role owning the listener schedules refresh and selects auto mode.

RelayHost serves the private relay and its UDP address discovery endpoint.
A local probe verified the observed port and rejected a wrong relay key.
The construct owns membership checks and live listener selection.
Discovery uses IPv4 multicast, handles A and AAAA records, and throttles
queries per browser. The caller schedules advertisements. Discovery was
checked with wire packets only. Pairing parses hex endpoint IDs and QUIC
requires proof of the corresponding private key before opening a stream.
