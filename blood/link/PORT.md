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
| src/iroh.rs | quic.blood, quic.c, relay.blood, pkarr.blood, tls.blood, quic_tests.blood, relay_tests.blood. Partial, see below |
| src/lane.rs | lane.blood, lane_tests.blood, quic.blood |
| src/link.rs | link.blood, readiness.blood, behavior_tests.blood. The caller drives dispatch |
| src/machine.rs | machine.blood |
| src/nearby.rs | nearby.blood, mdns.blood, mdns_tests.blood |
| src/pairing.rs | pairing.blood, join.blood, pairing_tests.blood |
| src/reconnect.rs | reconnect.blood |
| src/rng.rs | reconnect.blood uses std.sys.Random and ftll.retry |
| src/stdio.rs | stdio.blood, transport.blood |
| src/tls.rs | tls.blood, openssl.c, tls_tests.blood, tests/roots.c, rebuild-openssl.sh. The construct peeks at the first byte in its listen.blood |
| src/traffic.rs | traffic.blood |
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
  `poll_accept`, for incremental FTLL admission. For an established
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
  and `Relay.serve` with one loopback QUIC listener. The pool holds up to
  15 peer sockets per Blood poll batch. Idle routes expire after 40 seconds.
  A local iroh relay carried six Blood peers through one authenticated
  connection. With one stalled after QUIC authentication, five concurrent
  dialers each completed the FTLL handshake and a distinct 64 KiB echo.
  The acceptor handled these handshakes in sequence.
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
deployment flags. Both Linux targets cross-linked on macOS. They were
not run on Linux. GNU ld skips incompatible library directories. As in
`ftll.secrets`, for LLD on Linux arm64 select only `vendor/aarch64` in
the Linux `lib_dirs` before building. The test uses an in-memory trust store to check a valid
certificate and specific failures for untrusted, wrong-host and expired
certificates.

## Remaining compatibility work

A Rust peer can connect directly or through a known iroh v3 relay. OpenSSL
does not expose iroh's QUIC extensions for hole punching, address discovery
or multipath migration. A relayed connection stays relayed. Path telemetry and
network change handling remain unported.

For n0, call `MachineKey.publish_n0` with the active home relay on
connection and every five minutes from a separate task. This signs only
the home relay with the machine key. `IrohTarget.run` resolves the signed
DNS packet over n0's HTTPS pkarr endpoint and tries the advertised n0
relay first. Rust iroh-dns 1.6 verified and parsed a Blood packet and
Blood verified the Rust response locally. A single throwaway identity
connected to n0's US East relay, published and resolved its record.
The role owning the listener schedules refresh and selects auto mode.

The construct's relay service and access policy live outside this package.
Discovery uses IPv4 multicast, handles A and AAAA records, and throttles
queries per browser. The caller schedules advertisements. Discovery was
checked with wire packets only. Pairing parses hex endpoint IDs and QUIC
requires proof of the corresponding private key before opening a stream.
