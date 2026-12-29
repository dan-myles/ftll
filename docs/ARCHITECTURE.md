# Architecture

The desktop and CLI connect to one Construct. Each satellite owns its
checkouts, sessions and event log. `ftll up` runs both roles on one machine.

| Package under blood/ | Responsibility |
| --- | --- |
| desktop, ui, design | Mac services, application state, views and artwork |
| client, link, protocol | Local state, reconnect, pairing, framing and wire types |
| cli | Command entry points and registration of Construct subjects |
| construct, store | Authorization, routing, mirrored logs, migrations and receipts |
| satellite, worktree, files, terminals | Local execution and workspace ownership |
| opencode, backend | Session supervision and backend capabilities |

## Sending a message

The [client](../blood/client/README.md) saves the prepared bytes and request
ID before sending. The Construct routes the request to the owning satellite.
The satellite commits receipts with state changes. Reuse the original ID on
replay. A missing reply says nothing about whether the work happened.

On reconnect, resume from committed cursors. Keep each upload open through
its storage reply. An ordered subscription can deliver a command result
before its projection reaches a reader. Recheck the mirror before admitting
dependent work. Remirroring journals the reset and keeps the old database.

## Worker limits

A waiting task occupies a slot in Blood 0.0.26. A machine with at most 16
cores has only 254 waiting slots in the common configuration. Give each
listener one waiter and start work on demand. Keep blocking work off link
readers. Test long-lived services with BLOOD_THREADS=2 and a soft file limit
of 1024 as well as at the host default.

Use [link](../blood/link/README.md) for readiness and TLS, [store](../blood/store/README.md)
for transactions, [Construct subjects](../blood/construct/README.md) for registration,
and [OpenCode supervision](../blood/opencode/README.md) for stop, restart and edit races.

## Work that spans a restart

Authorize machine calls on the state owner. Set the peer from the link,
then prepare external work on a blocking worker. Commit only short checks,
state changes, events and the receipt in one transaction. Never wait for a
process or network reply inside that transaction.

After a restart, hold new messages for an active session until recovery
reports that it resumed or ended. Replay wake requests by their original
IDs. An interrupted build dispatch can occupy a slot until its lost-worker
deadline. Starting another build can duplicate work on a disconnected host.

Keep build tails and provisioning polls in independent migration subjects.
Adopt an existing table only after checking the exact schema and version.
Otherwise an older executable can see an unknown shared migration and
refuse to reopen its data.

## Host services

- Terminal workers pin the working directory through spawn. Retry a full
  writer queue. Stop the session before joining its writer. Resume a stopped
  process after hangup so it can exit and verify session membership before
  signalling any survivors.
- Blood's OTLP helper supports JSON for traces alone. The exporter uses
  HttpStream for traces, logs and metrics. Stop the sender before joining it
  and close the exporter after the join.
- The Slack worker rechecks the hub binding and credential versions before
  posting. Limit Socket Mode messages to 128 KiB. After a disconnect wait
  30 seconds unless credentials or settings changed.
- Sensitive settings skip history and ordinary retries. Match window, serial,
  level, revision and value before dropping an edit. A refused write carries
  no typed conflict code. Refresh and keep the draft for review.
