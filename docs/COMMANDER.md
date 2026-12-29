# The Construct

The Construct keeps the fleet registry and mirrors each satellite's log.
It authorizes clients, routes work and serves subscriptions. Keep one
Construct per fleet. For a machine doing both jobs, run `ftll up`.

A client pairs with a short-lived link. Verify the comparison words before
accepting a learned identity. Reconnect with the saved pin. Read, operate
and admin scopes apply to the authenticated device. A thread, captain or
hub call derives its identity from its live session. A tool cannot grant
itself access, pair a device or read credentials.

## Recovery

Record the request and its derived IDs before dispatch. Join concurrent
retries to the same result. A scheduler checks for an existing receipt
before placement. Only a confirmed busy refusal advances the send attempt.
Keep the outbox pump running so a durable wake can reach its thread.

The five highest subscription IDs belong to fleet, hub, automations, queue
and canvas. Keep custom subscriptions below them. Preserve incomplete
frames across readiness changes. A network change can move an authenticated
QUIC session back to its relay without losing subscriptions.

See [fleet operations](FLEET.md), [the MCP interface](MCP.md) and
[subject registration](../blood/construct/README.md).
