# Construct SSH

Register `subject()` and route machine SSH add and remove to `handle`.
Keep Rust until the CLI and satellite registration path supply the link layers.

| Rust under ftll-commander/src/ssh | Blood | Coverage |
| --- | --- | --- |
| mod.rs | link.blood | Input checks, target reservation, background enqueue, job steps, binary selection by triple, pairing, registration wait and failure categories. |
| remote.rs | remote.blood | Strict host keys, noninteractive SSH, shell quoting, bounded probe, version and digest checks, checked install from stdin, service and stdio commands. |
| link.rs | link.blood, supervisor.blood | Atomic ssh.json persistence, remember and forget, per-generation reconnect from one to sixty seconds, reset after thirty seconds. |

`Links` owns the job list, name reservations, trusted binary bytes, pairing
links and online state. Enqueue `run` once per reserved target. Reject a name
that belongs to the home machine or a different live link. Save a stdio link
after its first successful registration. Remove its saved entry before stopping
it. Restore links with `read` and `supervise` on startup. Serialize file writers.
`Sessions.serve` must bind the first satellite registration to the expected
machine within 120 seconds and tear down its child when the generation changes.
Use `contribute` to expose jobs only on admin snapshots.
Both services still need CLI implementations. Byte-level copy progress and
full diagnostic parity remain.

The parser test rejects malformed and duplicate fields. A temporary loopback
OpenSSH server exercised probe, copy of a harmless fixture through a quoted
path, version and digest readback, remember and forget, and refusal of unknown
and changed keys. No real satellite service was installed.
