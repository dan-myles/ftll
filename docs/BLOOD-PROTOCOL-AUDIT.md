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

## Results at 99cf86b9c

All four runs completed every request and receipt check. Thread reorder, which
had stopped an earlier build, passed in both modes after 3e73372d3.

| OpenCode | Requests per server | Different replies | Only Rust accepted | Only Blood accepted | Both refused differently |
| --- | ---: | ---: | ---: | ---: | ---: |
| Enabled | 367 | 95 | 8 | 5 | 82 |
| Disabled | 367 | 104 | 4 | 5 | 95 |

At this revision, a user could not archive a project, pin it, change its identity,
or schedule a thread to resume at a given time. With OpenCode, a user also could
not get a thread suggestion. The other three Rust successes used synthetic sign-in
flow IDs. Blood reported expiry instead of returning a sign-in state or accepting
cancellation. This probe cannot establish whether a real login would fail.

Both servers rejected setup repair, manual resume and OpenCode update in the
fixture. Blood had no handler for those requests. Git publication without an
account returned unreachable instead of unsupported. The other Git commands,
issue linking, clone, script and project creation probes matched.

Blood returned a Drive list for an unknown captain and login choices when Rust
refused. With OpenCode, Blood accepted a slash command Rust rejected. Later in
the sequence Blood accepted a queued message and shelved a thread Rust could no
longer find. Without OpenCode, Blood also returned a Chief thread, commands and
usage limits when Rust reported a backend error. These response types may change
the controls or errors shown to the user. Many other differences are internal
operations that both servers refused when submitted as a client.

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
| `git.publish` | err.unsupported → err.unreachable | err.unsupported → err.unreachable |
| `issue.act` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `issue.list` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `issue.view` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `message.send` | err.not_found → ok.message_queued | err.backend → err.unsupported |
| `placement.repo_add` | err.unreachable → err.conflict | err.unreachable → err.conflict |
| `pr.act` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `pr.diff` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `pr.list` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `pr.view` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `project.archive` | ok.accepted → err.unsupported:unrouted | ok.accepted → err.unsupported:unrouted |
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
| `thread.fork` |  | err.backend → err.unsupported |
| `thread.login_set` | err.unsupported → err.conflict | err.backend → err.conflict |
| `thread.logins` | err.unsupported → ok.thread_logins | err.backend → ok.thread_logins |
| `thread.move` |  | err.bad_request → err.not_found |
| `thread.move_project` | err.not_found → err.conflict |  |
| `thread.regenerate_title` | err.backend → err.conflict | err.backend → err.conflict |
| `thread.resume` | err.conflict → err.unsupported:unrouted | err.backend → err.unsupported:unrouted |
| `thread.resume_at` | ok.accepted → err.unsupported:unrouted | ok.accepted → err.unsupported:unrouted |
| `thread.rewind` | err.not_found → err.conflict | err.backend → err.not_found |
| `thread.shelve` | err.not_found → ok.placed |  |
| `thread.side_chat` |  | err.backend → err.unsupported |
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
