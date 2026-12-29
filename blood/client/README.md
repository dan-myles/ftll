# Connection and draft recovery

Use fresh channels and a fresh worker after a role change. Reconnect redials
the same identity. Wait for Connected before enabling actions. During backoff
the queue holds 64 operations. Report overflow and let the caller retry.
Credentials, private answers and single-use links must stay out of that queue.

If the local Construct can't launch, keep the worker and queued operations
alive. Each retry checks the listener before spawning another process.
Refused connections, changed pins and locked pairings need attention instead.

Keep a QUIC upload stream until the storage reply arrives. Closing after the
last write can reset it. Detaching a terminal closes the local view only.
Reattach with its existing ID and no open options. Close stops the remote process.

## Unsent messages

The desktop debounces ordinary composer changes, flushes dirty windows
before closing and drains the worker on quit. Never submit a private answer
or Sensitive operation. Use the authenticated LinkInfo.log as scope and
key new conversations by project. A Prompt holds text, quote, attachment
paths and optional conversation text. Files stay where the user chose them.

One prompt_worker per app consumes PromptJob values and writes under
FTLL_DATA_DIR/client/prompts. Load returns newest first. Pass the loaded
version to Save, then use each Saved version on the next edit. The empty
version starts a new draft. A competing edit keeps both copies. An empty
Prompt clears only the matching version after send or explicit clear.
Delete explicitly retires all copies. The desktop keeps checkpoints on
ThreadDeleted because a project move emits the same event. A worker lock covers the
read and durable replacement across app instances. Each private file has
a 64 MiB limit. Drafts expire after 90 days, abandoned staging files after
one day. Startup and Prune remove old files. Report Failed to the user.

## Sending across a restart

outbox.blood writes the exact prepared request, including local attachment
bytes, to a private .send file. The draft file then records that request
ID as pending in place of the submitted version. desktop/journal.blood
queues Op.Deliver only after both writes succeed. The worker checks the
Construct log before sending. Reopening after a kill or update scans the
same log and replays the stored bytes with the original ID. Pending copies
do not expire or appear as editable drafts. The composer shows “Checking
message delivery…” until confirmation. Sent and queued receipts retire
the pending copy. Refusal restores it. Send when back uses the same ID
and the deferred delivery policy. Subsequent edits keep their own versions.

Protocol 156 gives no replacement ID on deletion. The desktop offers
“Recover draft” in an empty composer on the same Construct when a saved
thread is missing. This includes intentionally deleted threads for the
normal 90-day retention period. Legacy drafts acquire owner metadata
when opened. Drafts orphaned before that migration have only a hashed
filename, so they cannot be attributed to a Construct safely.

Successive Returns start fresh drafts immediately. Each submission
has a separate request ID and pending checkpoint. The desktop waits
for the preceding reply in that thread before sending the next one.
Other threads proceed independently. Reopening reads pending versions
in insertion order, including when their timestamps match.
