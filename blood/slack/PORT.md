# Slack

- slack/mod.rs → bridge.blood. Re-read settings and the enabled hub before admitting a mention or reply. Home projects only the selected project's waiting notices. Answers go through Construct's notice queue.
- slack/socket.rs → socket.blood. Register settings.slack_list and the slack job. Socket is a host transport boundary. Workspace uses auth.test, Channels uses conversations.list (public and private, exclude archived), Members uses users.list, both pages of 20. Use a URL-encoded cursor. Open uses apps.connections.open with the app token. All other calls including views.publish use the bot token. Pin HTTPS to slack.com/api with no redirects, a 10 second deadline and a 128 KiB limit. Send publish asynchronously and drive Refresh from settings, hub and queue signals. Cancel on credential changes.
- Missing host transport, vault token retrieval, connection retry and signal wiring. No live Slack traffic was used.
