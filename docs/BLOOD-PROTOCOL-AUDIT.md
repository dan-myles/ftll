# Protocol 156 response comparison

The first pass used Blood d3efb904f and the Rust reference on macOS.
Each server received 345 distinct commands and 22 other requests through
`ftll up` over authenticated loopback TCP. The command names came from the
protocol's Rust serialization fixtures. Each temporary home had its own Git
project, file keychain and OpenCode thread, then restarted with
`--no-opencode` and external network connections blocked for the sweep.
Requests used the local project, thread and machine where available.
Provider, lease, account, run, transfer and missing-resource fixtures used
synthetic values. Build and credential commands were sent as a client, so
both sides should reject internal operations. No real forge or provider
accounts were used.

This compares the reply variant or rejection code. It does not establish
payload equality or exercise every nested action. A subscription reply only
confirms admission. The blob probe completed the transfer lane on both
servers. The account probe used a distinct synthetic key. A separate control
with identical key and label succeeded on Rust and exposed that value in
public metadata. Blood rejected it.
Thread reorder ran separately because it stopped the Blood process.
The SQLite projection used an ambiguous column name shared with
`json_each`. After 3e73372d3 qualified both references, a repeat
accepted the reorder and the same server answered search and update status.

Of 367 probes, 137 succeeded on Rust and 117 on Blood. Blood refused or lost
25 Rust successes. The reorder fix leaves 24 of these to follow up.
The other 116 differences include five Blood successes where Rust returned
an error and differences in rejection codes. A matching refusal gives no
evidence that a configured feature works. The `unrouted` suffix identifies
the satellite's generic unsupported-operation reply.

## Rust succeeded and Blood did not

| Request | Rust | Blood |
| --- | --- | --- |
| `autopilot.pause_all` | ok.accepted | err.conflict |
| `clone.list` | ok.repo.clones | err.unsupported |
| `clone.repos` | ok.repo.host_repos | err.unsupported |
| `clone.start` | ok.repo.clone | err.unsupported |
| `fleet.release` | ok.accepted | err.unsupported |
| `git.forge` | ok.forge | err.unsupported:unrouted |
| `git.init` | ok.accepted | err.unsupported:unrouted |
| `git.pr_refresh` | ok.accepted | err.unsupported:unrouted |
| `git.pr_unlink` | ok.accepted | err.unsupported:unrouted |
| `git.publish_owners` | ok.repo.publish_owners | err.unreachable |
| `git.refresh` | ok.accepted | err.unsupported:unrouted |
| `issue.link` | ok.accepted | err.unsupported |
| `machine.diagnose` | ok.diagnosis | err.unsupported |
| `placement.github_repos` | ok.repos.github | err.unreachable |
| `project.archive` | ok.accepted | err.unsupported:unrouted |
| `project.create` | ok.repo.created | err.unsupported:unrouted |
| `project.identity` | ok.accepted | err.unsupported:unrouted |
| `project.pin` | ok.accepted | err.unsupported:unrouted |
| `scripts.list` | ok.repo.scripts | err.unsupported:unrouted |
| `scripts.stop` | ok.accepted | err.unsupported:unrouted |
| `subscribe_automations` | ok.subscribed | err.unsupported |
| `terminal_close` | ok.accepted | err.unsupported |
| `terminal_list` | ok.terminals | err.unsupported |
| `thread.reorder` | ok.accepted | err.unreachable |
| `thread.resume_at` | ok.accepted | err.unsupported:unrouted |

## Other differences

| Request | Rust | Blood |
| --- | --- | --- |
| `build.bundle` | err.bad_request | err.unsupported |
| `build.cancel` | err.not_found | err.conflict |
| `build.have` | err.bad_request | err.unsupported |
| `build.logs` | err.not_found | err.conflict |
| `build.place` | err.bad_request | err.unsupported |
| `build.secret_run` | err.bad_request | err.unsupported |
| `build.snapshot` | err.bad_request | err.unsupported |
| `build.start` | err.bad_request | err.unsupported |
| `build.status` | err.bad_request | err.unsupported |
| `build.stop` | err.bad_request | err.unsupported |
| `build.watch` | err.bad_request | err.unsupported |
| `canvas.act` | err.not_found | err.bad_request |
| `canvas.clear` | err.not_found | err.bad_request |
| `canvas.describe` | err.not_found | err.bad_request |
| `captain.drive_history` | err.not_found | err.bad_request |
| `captain.drive_list` | err.not_found | ok.captain.drive |
| `captain.drive_read` | err.not_found | err.bad_request |
| `chief.open` | err.backend | ok.chief.chief |
| `chief.undo_idea` | err.conflict | err.not_found |
| `clone.cancel` | err.not_found | err.unsupported:unrouted |
| `command.list` | err.backend | ok.slash_commands |
| `command.run` | err.backend | err.unsupported:unrouted |
| `config.apply` | err.bad_request | err.unsupported |
| `credentials.apply` | err.bad_request | err.unsupported |
| `credentials.check` | err.bad_request | err.unsupported |
| `credentials.export` | err.bad_request | err.unsupported |
| `credentials.forget_all` | err.bad_request | err.unsupported |
| `credentials.local` | err.bad_request | err.unsupported |
| `credentials.sign_in` | err.bad_request | err.unsupported |
| `credentials.usage` | err.bad_request | err.unsupported |
| `delivery.retry` | err.backend | err.not_found |
| `device.catalog` | err.bad_request | err.unsupported |
| `device.held` | err.bad_request | err.unsupported |
| `device.lease` | err.bad_request | err.unsupported |
| `device.release` | err.bad_request | err.unsupported |
| `device.renew` | err.bad_request | err.unsupported |
| `device.run` | err.bad_request | err.unsupported |
| `device.setup` | err.bad_request | err.unsupported |
| `executor.install` | err.internal | err.backend |
| `feedback.merge` | err.bad_request | err.conflict |
| `feedback.task` | err.not_found | err.conflict |
| `files.open` | err.bad_request | err.internal |
| `fleet.setup` | err.bad_request | err.unsupported |
| `git.hook_preview` | err.conflict | err.unsupported:unrouted |
| `git.message` | err.backend | err.unsupported:unrouted |
| `git.pr_link` | err.conflict | err.unsupported:unrouted |
| `git.pr_resolve` | err.conflict | err.unsupported:unrouted |
| `git.pr_watch` | err.not_found | err.unsupported:unrouted |
| `git.publish` | err.unsupported | err.unsupported:unrouted |
| `git.push_preview` | err.conflict | err.bad_request |
| `git.restore` | err.not_found | err.unsupported:unrouted |
| `git.restore_plan` | err.not_found | err.unsupported:unrouted |
| `git.restore_undo` | err.not_found | err.unsupported:unrouted |
| `git.worktree_remove` | err.bad_request | err.unsupported:unrouted |
| `issue.act` | err.unsupported | err.conflict |
| `issue.list` | err.unsupported | err.conflict |
| `issue.view` | err.unsupported | err.conflict |
| `machine.reach` | err.unsupported | err.conflict |
| `message.send` | err.backend | err.unsupported |
| `placement.repo_add` | err.unreachable | err.conflict |
| `pr.act` | err.unsupported | err.conflict |
| `pr.diff` | err.unsupported | err.conflict |
| `pr.list` | err.unsupported | err.conflict |
| `pr.view` | err.unsupported | err.conflict |
| `provider.account` | err.backend | err.unsupported |
| `provider.list` | err.backend | err.unsupported |
| `provider.sign_in` | err.backend | err.unsupported |
| `provider.sign_in_cancel` | err.backend | err.unsupported |
| `provider.sign_in_code` | err.backend | err.unsupported |
| `provider.sign_in_wait` | err.backend | err.unsupported |
| `provision.delete` | err.not_found | err.bad_request |
| `provision.drain` | err.not_found | err.bad_request |
| `provision.resume` | err.not_found | err.bad_request |
| `provision.retry` | err.not_found | err.bad_request |
| `provision.stop` | err.not_found | err.bad_request |
| `queue.answer` | err.bad_request | err.unsupported |
| `repos.autopilot` | err.bad_request | err.unsupported |
| `repos.finish_clone` | err.bad_request | err.unsupported |
| `repos.heads` | err.bad_request | err.unsupported |
| `repos.prepare_clone` | err.bad_request | err.unsupported |
| `repos.receive` | err.bad_request | err.unsupported |
| `repos.send` | err.bad_request | err.unsupported |
| `run.interrupt` | err.backend | err.unsupported |
| `scene_watch` | err.not_found | err.unsupported |
| `scripts.run` | err.not_found | err.unsupported:unrouted |
| `setup.fix` | err.backend | err.unsupported:unrouted |
| `subscribe_live` | err.bad_request | err.unsupported |
| `subscribe_log` | err.bad_request | err.unsupported |
| `terminal_attach` | err.not_found | err.unsupported |
| `terminal_resize` | err.not_found | err.unsupported |
| `thread.clear` | err.backend | err.unsupported |
| `thread.compact` | err.backend | err.unsupported:unrouted |
| `thread.configure` | err.backend | err.unsupported |
| `thread.fork` | err.backend | err.unsupported:unrouted |
| `thread.login_set` | err.backend | err.conflict |
| `thread.logins` | err.backend | ok.thread_logins |
| `thread.move` | err.bad_request | err.not_found |
| `thread.regenerate_title` | err.backend | err.unsupported:unrouted |
| `thread.resume` | err.backend | err.unsupported:unrouted |
| `thread.rewind` | err.backend | err.not_found |
| `thread.side_chat` | err.backend | err.unsupported:unrouted |
| `thread.suggest` | err.backend | err.unsupported:unrouted |
| `tool.answer` | err.not_found | err.bad_request |
| `tool.secret_answer` | err.conflict | err.bad_request |
| `transfer.abandon` | err.bad_request | err.unsupported |
| `transfer.export` | err.bad_request | err.unsupported |
| `transfer.freeze` | err.bad_request | err.unsupported |
| `transfer.import` | err.bad_request | err.unsupported |
| `transfer.release` | err.bad_request | err.unsupported |
| `transfer.thaw` | err.bad_request | err.unsupported |
| `update.apply` | err.bad_request | err.auth |
| `update.fleet` | err.bad_request | err.conflict |
| `update.now` | err.conflict | err.unsupported |
| `update.opencode` | err.unsupported | err.unsupported:unrouted |
| `update.release` | err.bad_request | err.auth |
| `usage.limits` | err.backend | ok.usage_limits |
