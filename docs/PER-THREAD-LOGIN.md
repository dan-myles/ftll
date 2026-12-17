# Per-thread login (b54R)

Proposal for review. Two threads on one machine need different logins for the same provider
at the same time. Only the user picks a login or switches at a limit.

## Why separate servers

OpenCode 2.4.6 selects one credential per integration per server. In the
[pinned API](../native/crates/ftll-opencode/openapi/opencode-2.4.6.json), `credential.activate`
takes a credential ID and `credential.switched` names the integration. Neither `session.create`,
`Model.Ref` nor `session.prompt` accepts a credential. In five disposable server pairs, changing
the active fake key on A left B unchanged. A retained its selection after restart.

| Option | Cost and risk |
| --- | --- |
| **Isolate each non-default login (recommended)** | Concurrent turns today. Each live profile needs a server, watchdog and DB. Recovery must route to the right profile. |
| Sequence logins on one server | Saves memory. Approvals block other logins. A background wake after a switch could bill the wrong account. |
| Add upstream session auth | One process, but FTLL must wait for a supported release covering children, refresh and recovery. |

## Routing and lifetime

A thread follows the machine default or pins a provider and stable `AccountId`. Record the
effective account on each accepted message and run. Under the thread gate, recheck provider,
scope and credential version before dispatch. Steers, retries, children and replay keep that
account. Drain affected turns before changing defaults. Move pins that cease to match the
default before their next turn.

Share one lazy start per login and project trust policy. Allow **one extra live server**
beyond the primary and optional restricted server per machine. The ten servers on Apple silicon
used 293 MiB median RSS each (289–299 MiB, `ps` after two idle seconds, no generation).
RSS counts shared pages and does not predict peak use.

Stop after five idle minutes or reclaim an idle server sooner. Queue competing profiles durably
in arrival order before claiming thread slots. Drain the current profile when another waits.
Runs, children, approvals, pending sends and recovery prevent eviction. Allow answers and steers.

## Credentials and recovery

Each extra profile owns `opencode/profiles/<account-id>/<policy>/` under satellite data,
including `opencode.db` (sessions and auth), XDG trees, config and PID file. Use 0700 directories,
0600 files, separate loopback passwords and scoped tool tokens. Allowlist environment and config.
Separate paths cannot defend against hostile code running as the same OS user.

Provision each server directly through [Vault](BYOK.md). Give an extra server only its login.
Replace the primary's all-account install with active accounts only. Keep restricted profiles
limited to managed API keys. Reject pins for external servers and external logins. Never
copy secrets between instances or put them in events, receipts, logs or outboxes.

One server per machine owns each OAuth refresh. Flush rotations to Vault before handing off
ownership. Reject writes against stale versions.
On expiry, refresh or pause for sign-in. On removal or scope loss, durably block dispatch and
refresh, stop affected work and wipe even stopped copies before acknowledging. Finish cleanup
on boot. Offline machines learn revocations on reconnect. Reauthorize before replay. Keep a
missing pin blocked and the transcript readable until the user chooses another login.

Give each profile its own [pump](../native/crates/ftll-opencode/src/pump.rs). Match events by
profile, session and server generation. On restart, reap verified survivors and give each
instance its sessions and checkpoints via `OpenCode::know`. Recover unfinished work first.
After gaps the [spine](../native/crates/ftll-opencode/src/session.rs) reads back messages,
prompts, approvals and children before replay. Discard stale events. Reuse original message IDs.

## Delivery order and tests

Keep the capability off until all four backend changes land.

1. **Binding.** Bump the protocol for revision-checked selection, thread pin, effective run
   account and wait reason. Append a satellite migration for session ownership, queued and run
   accounts and pending moves. Old rows follow the default. Race pin, default and send. Crash
   across admission. Simulate duplicate commands and assert one account per accepted message.
2. **Supervision.** Race first use and idle stop. Kill around spawn, registration, send and
   checkpoint. Simulate stream gaps, identical session IDs and restarts. Assert the cap,
   one owner and no duplicate turn.
3. **Vault.** Race refresh and revoke. Crash around rotation, wipe and acknowledgement.
   Simulate lost pushes. Assert revoked versions stay blocked. Scan other profiles and logs
   for canary keys.
4. **Switching.** Freeze an idle thread with no pending work. Keep its FTLL history. Start a
   fresh destination session with a stable move ID and user-approved brief. Stop the idle
   source server first if the cap requires it. Commit the route atomically, then retire the
   old session. Recheck scope on machine moves. Race sends and crash at each step. Resume
   committed moves or discard staged sessions and thaw the source.
   Simulate switching back and assert one writable route.
5. **UI.** Test the picker, default, waits, sign-in and active counts in Settings and the
   composer with Runtime, Reduce Motion and both themes.
6. **Desktop.** Verify concurrent keys at one fake provider using real servers. Restart
   mid-turn, revoke one login and prove the other continues.

**Decision for Dan.** Accept one extra server and watchdog plus a persistent session DB per
used login and trust policy? The default and one other login can run together. A third waits.
