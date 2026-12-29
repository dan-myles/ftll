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

Before the fixture sweep, both servers run the same workflows against
`scripts/blood-audit-agent`, a loopback OpenCode stand-in. The audit checks that
a fork and side chat contain the completed assistant response, the regenerated
title is stored, and the suggestion and Git commit subject match the generated
text. A second turn is interrupted and must complete after resume.

Three separate sign-ins use attempt IDs issued by the stand-in. The audit
checks code submission, polling from pending to complete, and receipt of the
cancellation by the provider. A local bare repository supplies the clone.
The audit compares its tip and file contents, then checks the stored project
name, pin and archive timestamp. These workflows use no external accounts.

## Results at 653df763c

Both servers completed all the workflows and all 367 requests per mode. Every
receipt replayed. No request succeeded only in Rust, and no response used the
satellite's generic unsupported-command message.

| OpenCode | Requests per server | Different replies | Only Rust accepted | Only Blood accepted | Both refused differently |
| --- | ---: | ---: | ---: | ---: | ---: |
| Enabled | 367 | 76 | 0 | 4 | 72 |
| Disabled | 367 | 81 | 0 | 1 | 80 |

Both modes returned `terminals` for `terminal_list` and `accepted` for
`terminal_close`, `project.archive`, `project.identity`, `project.pin` and
`thread.resume_at`. The close request used a fixture terminal ID. The resume
request cleared a schedule. The separate workflows verified that the project
changes persisted.

With OpenCode enabled, Blood returned login choices, accepted a slash command,
queued a message and shelved a thread where Rust refused. With OpenCode disabled,
Blood returned a Chief thread where Rust reported a backend error. An earlier
enabled sweep had one fewer difference because both servers refused the fork
fixture with the same error. Both servers successfully forked a completed turn
in the separate workflow.

This measures the listed workflows and one input per request in each mode.
It cannot establish parity for every input, background job or subscription
update. For example, this comparison does not measure Git refresh timing or
automatic cleanup of archived worktrees.

## Differences

An empty cell indicates matching replies in that mode. Each pair lists Rust first.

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
| `chief.open` |  | err.backend → ok.chief.chief |
| `command.run` | err.conflict → ok.message_sent |  |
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
| `issue.act` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `issue.list` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `issue.view` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `message.send` | err.not_found → ok.message_queued |  |
| `placement.repo_add` | err.unreachable → err.conflict | err.unreachable → err.conflict |
| `pr.act` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `pr.diff` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `pr.list` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `pr.view` | err.unsupported → err.conflict | err.unsupported → err.conflict |
| `provider.account` |  | err.backend → err.unsupported |
| `provider.list` |  | err.backend → err.unsupported |
| `provider.sign_in` |  | err.backend → err.unsupported |
| `provider.sign_in_cancel` |  | err.backend → err.unsupported |
| `provider.sign_in_code` |  | err.backend → err.unsupported |
| `provider.sign_in_wait` |  | err.backend → err.unsupported |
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
| `setup.fix` | err.backend → err.conflict | err.backend → err.unsupported |
| `subscribe_live` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `subscribe_log` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `thread.clear` | err.not_found → err.conflict | err.backend → err.unsupported |
| `thread.compact` | err.not_found → err.conflict |  |
| `thread.configure` |  | err.backend → err.unsupported |
| `thread.delete` | err.not_found → err.conflict |  |
| `thread.fork` | err.conflict → err.backend | err.backend → err.unsupported |
| `thread.login_set` | err.unsupported → err.conflict |  |
| `thread.logins` | err.unsupported → ok.thread_logins |  |
| `thread.move` |  | err.bad_request → err.not_found |
| `thread.move_project` | err.not_found → err.conflict |  |
| `thread.regenerate_title` | err.backend → err.conflict | err.backend → err.conflict |
| `thread.resume` |  | err.backend → err.conflict |
| `thread.rewind` | err.not_found → err.conflict | err.backend → err.not_found |
| `thread.shelve` | err.not_found → ok.placed |  |
| `thread.side_chat` |  | err.backend → err.unsupported |
| `transfer.abandon` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `transfer.export` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `transfer.freeze` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `transfer.import` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `transfer.release` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `transfer.thaw` | err.bad_request → err.unsupported | err.bad_request → err.unsupported |
| `update.app` | err.unsupported → err.conflict | err.unsupported → err.conflict |
