# Construct SSH

Register `subject()` and route machine SSH add and remove to `handle`.
The CLI shares one session across handlers and the Fleet snapshot.

| Rust under ftll-commander/src/ssh | Blood | Coverage |
| --- | --- | --- |
| mod.rs | link.blood | Input checks, target reservation, background enqueue, job steps, binary selection by triple, pairing, registration wait and failure categories. |
| remote.rs | remote.blood | Strict host keys, noninteractive SSH, shell quoting, bounded probe, version and digest checks, checked install from stdin, service and stdio commands. |
| link.rs | link.blood, live.blood, session.blood | Atomic ssh.json persistence, remember and forget, per-generation reconnect from one to sixty seconds, reset after thirty seconds. |

Keep `session()` for the listener lifetime, call `serve(state,config,work,live)`
for SSH work, and use `contribute(mut snapshot,jobs(state))` for admin views.
The connect job runs one queued add or one due reconnect. The broker checks
the registered machine and owns the child. Only a successful registration
is saved. Removal writes the updated settings before asking the broker to
detach. Service installs use a five-minute pairing for the chosen machine. Host key, identity, DNS, network, configuration, copy and service failures
have local remedies. Remote output stays private. Byte-level copy progress
and suggested shell commands remain unimplemented.

The parser test rejects malformed and duplicate fields. A temporary loopback
OpenSSH server exercised probe, copy of a harmless fixture through a quoted
path, version and digest readback, remember and forget, and refusal of unknown
and changed keys. A fixture checked join and service arguments in order.
No real satellite service was installed.

With the assembled Blood CLI, the reference
Rust client followed an add through local OpenSSH, copied a Blood satellite,
and saw it register. After a Construct restart the saved target logged in
again. Removing it during reconnect cleared the file and detached the link.
