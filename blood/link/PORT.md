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
| src/iroh.rs | quic.blood, quic.c, relay.blood, tls.blood, quic_tests.blood, relay_tests.blood. Partial, see below |
| src/lane.rs | lane.blood, lane_tests.blood, quic.blood |
| src/link.rs | link.blood, readiness.blood, behavior_tests.blood. The caller drives dispatch |
| src/machine.rs | machine.blood |
| src/nearby.rs | nearby.blood, mdns.blood, mdns_tests.blood |
| src/pairing.rs | pairing.blood, join.blood, pairing_tests.blood |
| src/reconnect.rs | reconnect.blood |
| src/rng.rs | reconnect.blood uses std.sys.Random and ftll.retry |
| src/stdio.rs | stdio.blood, transport.blood |
| src/tls.rs | tls.blood, openssl.c, tls_tests.blood, bundle-macos.sh. The construct peeks at the first byte in its listen.blood |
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
  relay uses the OpenSSL trust roots and hostname verification. Only the
  explicit n0 mode selects n0 hosts. A receiving peer can use `Relay.open`
  and `Relay.forward` with a dedicated loopback UDP socket per peer.
  Only QUIC packets cross the relay. The inner handshake independently
  authenticates both peers. `MachineKey.relay_identity` and
  `Stream.relay_server` provide TLS for the construct's relay server.

## Compatibility and limits

The stock Blood QUIC client failed against iroh 1.6 with TLS alert 296
(`IncorrectCertificateTypeExtension`). OpenSSL 4 supplies TLS 1.3, RFC 7250
raw Ed25519 public keys, signatures and QUIC with ALPN `ftll/1`. The two C
files bridge OpenSSL callbacks, macros and DER pointers. No vendored code.
Run `bundle-macos.sh` on the executable before signing it and its two copied
libraries. Verify the minimum OS and provide OpenSSL trust roots in the
release environment. Homebrew's libraries on the build host target macOS 27.

A Rust peer can connect directly or through a known iroh v3 relay. OpenSSL
does not expose iroh's QUIC extensions for hole punching, address discovery
or multipath migration. A relayed connection stays relayed. Public DNS
endpoint publication and lookup, path telemetry and a shared multi-peer
relay endpoint remain unported. The public n0 hosts were not contacted.
The construct's relay service and access policy live outside this package.
Discovery uses IPv4 multicast, handles A and AAAA records, and throttles
queries per browser. The caller schedules advertisements. Discovery was
checked with wire packets only. Pairing parses hex endpoint IDs and QUIC
requires proof of the corresponding private key before opening a stream.
