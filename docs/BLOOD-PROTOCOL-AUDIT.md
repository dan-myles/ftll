# Protocol 156 response comparison

Run `scripts/blood-protocol-audit.sh REFERENCE_FTLL OPENCODE` on macOS from the repository root.
The script builds committed HEAD and compares it with the reference binary using
authenticated loopback TCP, fresh temporary homes, file keychains and a sandbox
that blocks external network connections. The sandbox refuses setuid executables,
including macOS `/bin/ps`. The audit build uses libproc to read the OpenCode
process start time instead. It cannot adopt a previous OpenCode process.

Both servers receive 345 commands and 22 other requests from protocol fixtures
with OpenCode 2.4.6, then again after seeding a thread and restarting without
OpenCode. The script fails if a request loses its reply, times out, stops the
server or prevents an earlier project-add receipt from replaying on a new connection.
The report compares reply variants and error codes only. Subscriptions check admission.
A synthetic key and label are distinct. The blob transfer completes on its own lane.
Some probes share state, so a difference in one command can affect later ones.

## Results at 354532e2c

Both runs completed every request and replay. With OpenCode, 105 replies differed.
Rust accepted 13 requests that Blood refused. Blood accepted five that Rust refused.
Without OpenCode the counts were 112, eight and five. A prior crash when reordering
threads was fixed in 3e73372d3. This snapshot predates several fixes on main.

The app could not start a clone, link an issue, release a fleet lease, create,
archive, pin or change the identity of a project or resume at a message. With
OpenCode it also could not draft Git text or suggest a reply. Three sign-in
requests used synthetic flow IDs and returned expired. This does not establish
that a real sign-in fails. Rust had already lost the test thread when it rejected
message delivery and shelving. The differing error codes for client requests
to internal build, device, credential and transfer operations mostly indicate
different ways of refusing the same unauthorized operation.

## Differences

An empty cell indicates matching replies in that mode. Each pair lists Rust first.
The suffix `unrouted` identifies the satellite's generic unsupported-command response.

| Request | With OpenCode | Without OpenCode |
| --- | --- | --- |
| `build.bundle` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `build.cancel` | err.not_found → err.conflict | err.not_found → err.conflict |
| `build.have` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `build.logs` | err.not_found → err.conflict | err.not_found → err.conflict |
| `build.place` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `build.secret_run` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `build.snapshot` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `build.start` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `build.status` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `build.stop` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `build.watch` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `canvas.act` | err.not_found → err.bad_request | err.not_found → err.bad_request |
| `canvas.clear` | err.not_found → err.bad_request | err.not_found → err.bad_request |
| `canvas.describe` | err.not_found → err.bad_request | err.not_found → err.bad_request |
| `captain.drive_history` | err.not_found → err.bad_request | err.not_found → err.bad_request |
| `captain.drive_list` | err.not_found → ok.captain.drive | err.not_found → ok.captain.drive |
| `captain.drive_read` | err.not_found → err.bad_request | err.not_found → err.bad_request |
| `chief.open` |  | err.backend → ok.chief.chief |
| `chief.undo_idea` | err.conflict → err.not_found | err.conflict → err.not_found |
| `clone.cancel` | err.not_found → err.unsupported:unrouted | err.not_found → err.unsupported:unrouted |
| `clone.start` | ok.repo.clone → err.unsupported:unrouted | ok.repo.clone → err.unsupported:unrouted |
| `command.list` |  | err.backend → ok.slash_commands |
| `command.run` | err.conflict → ok.message_sent | err.backend → err.unsupported |
| `config.apply` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `credentials.apply` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `credentials.check` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `credentials.export` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `credentials.forget_all` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `credentials.local` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `credentials.sign_in` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `credentials.usage` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `delivery.retry` |  | err.backend → err.not_found |
| `device.catalog` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `device.held` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `device.lease` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `device.release` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `device.renew` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `device.run` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `device.setup` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `executor.install` | err.internal → err.backend | err.internal → err.backend |
| `feedback.merge` | err.bad_request → err.conflict | err.bad_request → err.conflict |
| `feedback.task` | err.not_found → err.conflict | err.not_found → err.conflict |
| `files.open` | err.bad_request → err.internal | err.bad_request → err.internal |
| `fleet.release` | ok.accepted → err.unsupported | ok.accepted → err.unsupported |
| `fleet.setup` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `git.message` | ok.git_message → err.unsupported:unrouted | err.backend → err.unsupported:unrouted |
| `git.publish` | err.unsupported → err.unreachable | err.unsupported → err.unreachable |
| `git.push_preview` | err.conflict → err.bad_request | err.conflict → err.bad_request |
| `issue.act` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `issue.link` | ok.accepted → err.unsupported | ok.accepted → err.unsupported |
| `issue.list` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `issue.view` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `message.send` | err.not_found → ok.message_queued | err.backend → err.unsupported |
| `placement.repo_add` | err.unreachable → err.conflict | err.unreachable → err.conflict |
| `pr.act` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `pr.diff` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `pr.list` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `pr.view` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `project.archive` | ok.accepted → err.unsupported:unrouted | ok.accepted → err.unsupported:unrouted |
| `project.create` | ok.repo.created → err.unsupported:unrouted | ok.repo.created → err.unsupported:unrouted |
| `project.identity` | ok.accepted → err.unsupported:unrouted | ok.accepted → err.unsupported:unrouted |
| `project.pin` | ok.accepted → err.unsupported:unrouted | ok.accepted → err.unsupported:unrouted |
| `provider.account` |  | err.backend → err.unsupported |
| `provider.list` |  | err.backend → err.unsupported |
| `provider.sign_in` |  | err.backend → err.unsupported |
| `provider.sign_in_cancel` | ok.accepted → err.expired | err.backend → err.unsupported |
| `provider.sign_in_code` | ok.provider.sign_in_state → err.expired | err.backend → err.unsupported |
| `provider.sign_in_wait` | ok.provider.sign_in_state → err.expired | err.backend → err.unsupported |
| `provision.delete` | err.not_found → err.bad_request | err.not_found → err.bad_request |
| `provision.drain` | err.not_found → err.bad_request | err.not_found → err.bad_request |
| `provision.resume` | err.not_found → err.bad_request | err.not_found → err.bad_request |
| `provision.retry` | err.not_found → err.bad_request | err.not_found → err.bad_request |
| `provision.stop` | err.not_found → err.bad_request | err.not_found → err.bad_request |
| `queue.answer` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `repos.autopilot` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `repos.finish_clone` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `repos.heads` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `repos.prepare_clone` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `repos.receive` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `repos.send` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `run.interrupt` |  | err.backend → err.unsupported |
| `scene_watch` | err.not_found → err.unsupported | err.not_found → err.unsupported |
| `setup.fix` | err.backend → err.unsupported:unrouted | err.backend → err.unsupported:unrouted |
| `subscribe_live` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `subscribe_log` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `thread.clear` | err.not_found → err.conflict | err.backend → err.unsupported |
| `thread.compact` | err.not_found → err.conflict | err.backend → err.unsupported |
| `thread.configure` |  | err.backend → err.unsupported |
| `thread.delete` | err.not_found → err.conflict |  |
| `thread.fork` | err.conflict → err.unsupported:unrouted | err.backend → err.unsupported:unrouted |
| `thread.login_set` | err.unsupported → err.conflict | err.backend → err.conflict |
| `thread.logins` | err.unsupported → ok.thread_logins | err.backend → ok.thread_logins |
| `thread.move` |  | err.bad_request → err.not_found |
| `thread.move_project` | err.not_found → err.conflict |  |
| `thread.regenerate_title` | err.backend → err.unsupported:unrouted | err.backend → err.unsupported:unrouted |
| `thread.resume` | err.conflict → err.unsupported:unrouted | err.backend → err.unsupported:unrouted |
| `thread.resume_at` | ok.accepted → err.unsupported:unrouted | ok.accepted → err.unsupported:unrouted |
| `thread.rewind` | err.not_found → err.conflict | err.backend → err.not_found |
| `thread.shelve` | err.not_found → ok.placed |  |
| `thread.side_chat` | err.conflict → err.unsupported:unrouted | err.backend → err.unsupported:unrouted |
| `thread.suggest` | ok.suggestion → err.unsupported:unrouted | err.backend → err.unsupported:unrouted |
| `tool.answer` | err.not_found → err.bad_request | err.not_found → err.bad_request |
| `tool.secret_answer` | err.conflict → err.bad_request | err.conflict → err.bad_request |
| `transfer.abandon` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `transfer.export` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `transfer.freeze` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `transfer.import` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `transfer.release` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `transfer.thaw` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `update.app` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `update.apply` | err.bad_request → err.auth | err.bad_request → err.auth |
| `update.fleet` | err.bad_request → err.conflict | err.bad_request → err.conflict |
| `update.opencode` | err.unsupported → err.unsupported:unrouted | err.unsupported → err.unsupported:unrouted |
| `update.release` | err.bad_request → err.auth | err.bad_request → err.auth |
| `usage.limits` |  | err.backend → ok.usage_limits |
