# services (none yet)

Hosted services, added only when something can't be done peer-to-peer:

- `relay`: our own iroh relays, once the public ones aren't enough.
- `push`: APNs and FCM delivery for mobile notifications.
- `accounts`: sign-in and syncing your machine list across devices.

Each service is one binary crate in `services/<name>`, depending on `crates/*`, never on another service.
