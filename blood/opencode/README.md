# OpenCode supervision

Dispatch the CLI flag `--watchdog` to `ftll.opencode.watchdog()` before starting the daemon.
Use separate high loopback ports and distinct project-config flags for the two
servers. Capture `inherited()` before starting worker tasks. Call `launch_server`
with that environment in each supervisor task. Keep the initial clients in a
shared mutex around `State`. Restore each session and its last checkpoint with
`State.know`. Provide `ftll.backend.Events` and `OpenCode` with a shared handle.
Provide `std.tasks.PoolTasks` for `pump` and `supervise`. Each pump owns a shell
reader across stream retries. Live events and child lookups wake it when a
shell or an unclaimed child needs attention. It polls every 150 ms while
work remains and waits on a channel when both sets are empty.
The supervisor consumes its Server and closes it on exit. A caller taking over
server management can use `hold_server`, `take_server` and `Adopted.close`.

## Restart

Restore outstanding sends with `State.restore_send` after `State.know` and
before supervision. The supervisor keeps the prompt only until delivery or
withdrawal. Keep the same message ID if delivery is uncertain. An inactive
restored run without a terminal marker ends as interrupted.

After an unanswered Stop, a new send waits up to 25 seconds for replacement,
then reports the unresolved Stop. No stop outcome is inferred from a timeout.
The supervisor retires that server once it can do so without disrupting other work.

Managed keys are mirrored on credential writes. Call sync_keys at startup and after replacement before accepting restricted sessions.
Provider checks use HTTPS with redirects disabled.

## Rewinding a conversation

OpenCode 2.4.6 records a Git tree even with `files:false`. The snapshot is
the checkout at staging, not a list of changes. Commit removes messages
without checking out that tree. Only commit a snapshot with an explicit
empty file list, the expected whole message and exactly one new event.
After a lost commit reply, check for two events and the missing message.

Edit with files uses one satellite request. The satellite saves the rewind
cursor and both Git trees before writing files. On restart, it rolls back the
file selection if OpenCode never staged the edit. When the outcome is still
unknown, Source control → Undo restore remains available. Undo refuses to
overwrite later edits and never recreates removed messages.

## Edit approvals

OpenCode can end a tool execution without replying to the permission. A terminal
event expires that session’s tool approvals before the run ends. A child’s
requests stay open until its own execution ends.

Before approving a file edit, FTLL checks each target against the source tool’s
recorded start. A new path must still be absent. A modified file must predate
the tool in both modification and status-change time. This check works after a
reconnect and covers edits outside the patch. A same-millisecond change can
cause a conservative refusal. OpenCode 2.4.6 offers no conditional write after
the reply, so writes racing the interval between approval and application can
still conflict.

## Busy tools

The MCP listener can return HTTP 503 with Retry-After when all 64 connection
slots are occupied. OpenCode 2.4.6 passes that failure to the model as a
tool error. It does not retry automatically. Retry a read after the delay.
For a write, check its receipt before deciding whether another call is safe.
