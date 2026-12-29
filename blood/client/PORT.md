# Blood app client

Use ftll.client.launch before opening the window. Pass its Launch and two
bounded channels to run on a scoped worker. Send Op values without blocking
and drain Update values in order on the host. Close the update channel and
cancel the task when the last window closes. Root providers are std.sys.Host,
std.os.Libc, std.tasks.PoolTasks, ftll.link.OpenSsl and ftll.keychain.Security.
The desktop uses Scripted only with an explicit scene. A fresh installation
can select local startup with --run-here or pipe a TLS client pairing link
to --pair-stdin. No pairing link belongs in process arguments.

Paths below are relative to native/crates/ftll-client/src. Partial or missing
rows block cutover.

| Rust | Blood | Coverage |
| --- | --- | --- |
| lib.rs | connection.blood, local.blood | Launch and local configuration |
| role.rs | role.blood | Role discovery, choice and service detection |
| local.rs | local.blood | Detached startup and handover checks. Service install in this_mac.blood |
| remote.rs | remote.blood | Partial. TLS code pairing, saved pin and forget. Missing QUIC, ask and LAN browser |
| connection.rs | connection.blood | Partial. Shell and thread resume, command retry, terminal lanes. Missing fleet streams, grep and blob transfers |
| store.rs | store.blood, connection.blood, ../ui/client.blood | Partial. Shell and selected thread. Missing ancillary views |
| store/composer.rs | ../ui/client.blood, ../protocol/composer.blood | Partial. Queue and snapshot, missing some delivery events |
| store/sidebar.rs | store.blood | Partial. Projects, thread lifecycle and status, missing organization events |
| terminal.rs | terminal.blood, connection.blood | Partial. Attach, output, input, resize and reconnect. Missing list, close, multiple terminals |
| device.rs | device.blood | Partial. Bounded attachments, preferences and command install. Missing device worker and time zone |
| session_file.rs | session_file.blood | Selected file import and format allowlists |
| userdata.rs | userdata.blood | Partial. Bounded reads and atomic replacement, missing writer batching |
| userdata/print.rs | dropped | Rune sidebar pixel cache has no consumer in Blood |
| app_update.rs | app_update.blood | Partial. Version refusal, exact signed download, consent-time recheck and rollback. Missing fleet offer handling and signed fake server test |
| this_mac.rs | this_mac.blood | Survey, stop, role change and removal. Removal not exercised |
| stage.rs | media.blood | Stage frames, orbit and view replay |
| screen.rs | media.blood | Device screen bytes and input |

needs ftll.protocol: a public TerminalDecoder constructor to reuse the wire decoder.
needs ftll.ui: asynchronous preference replies, navigation by thread ID and
a live connection label in chrome. Live preferences currently return Unavailable.
