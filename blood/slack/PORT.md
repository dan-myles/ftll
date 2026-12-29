# Slack

- slack/mod.rs → bridge.blood. Re-read settings and the enabled hub before admitting a mention or reply. Home projects only the selected project's waiting notices. Answers go through Construct's notice queue. The queue transaction still starts separately from the binding check.
- slack/socket.rs → socket.blood, web.blood and frames.blood. Register settings.slack_list and the slack job. Provide Tls and the standard Host dependencies. The API client reads the scoped bot and app tokens through ftll.vaults, verifies public TLS using ftll.link's OpenSSL wrapper, pins the API host and refuses redirects. Socket Mode verifies the upgrade, masks sends, handles control frames and caps messages at 128 KiB. Changes to the binding or credentials end the session.
- The host must restart disconnected jobs after 30 seconds and wake disabled jobs on settings changes. Home publication runs synchronously. The tests use a directory fixture and WebSocket vectors. No live Slack traffic was used.
