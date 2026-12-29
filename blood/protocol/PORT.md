# Protocol port

| Rust source | Blood source | Coverage |
|---|---|---|
| src/lib.rs | lib.blood, wire.blood | Version, line codec and byte count. Millis uses i64. |
| src/ids.rs | ids.blood | Typed scalar IDs, Seq and is_plain. Read the value field directly. |
| src/link.rs | link.blood | Handshake, version refusals, frame limits and KIND_ constants. |
| src/lane.rs | lane.blood | Lane tickets, transfer limits and validated blob IDs. |
