# Satellite machine services

| Rust source | Blood coverage and remaining work |
| --- | --- |
| transfer.rs | transfer.blood supplies transfer_subject(), refuse_moving() and commit_move() for freeze, thaw and release. Call commit_move on the state owner after stopping an interrupted run and cleaning up the released workspace. It owns the receipt transaction. Missing host routing, live run gate, Git cleanup, manifest, landing and abandon. |
| transfer/group.rs | Missing group history and worktree preparation. |
| credentials.rs | credentials.blood reconciles snapshots, preserves refreshed credentials, checks versioned acknowledgements, captures sign-ins, checks provider keys, reads usage and forgets managed copies. Missing usage cache and scan scheduling. |
| credentials/, executor.rs | Missing pinned gateway, aliases, proxy, selection and executor. |
| loadout/mod.rs, files.rs, deadbolt.rs | loadout.blood and loadout_files.blood validate items, fetch skills, resolve Deadbolt, render through ftll.opencode, gate secret-dependent servers on restart and atomically replace owned files. Missing restart scheduling, Deadbolt status and provider aliases. |
| trust.rs | trust.blood resolves pinned, paired QUIC and numeric loopback targets and constructs the authenticated hello. Missing host connection. ftll.link needs a MachineKey constructor for a 32-byte keychain seed. |
| settings.rs, manage.rs, manage/ | manage.blood commits project trust, runtime mode, grant revocation, titles, placement, unread markers and groups. Missing title propagation, fork, deletion, relocation and settings hooks. |
| update.rs | update.blood handles binary fetch, digest verification, signed release staging, update admission, startup markers, backup and launch. update_watch.blood runs the PID-checked watchdog and rollback. Missing CLI argument dispatch, host integration, handoff and release staging cleanup. |
| fleet, build, devices, baku, artifacts, visuals | Missing satellite routing and worker supervision. |

Use one UpdateGate on the state owner. Call enter before admitting work and
leave when it becomes visible in runs or builds. Call begin before preparing
a release or fetching a binary, cancel on preparation failure, and try_idle
before install. No network or process calls belong in the store transaction.
A successful install keeps admission closed until process exit. Call
update_registered after construct registration. The CLI supplies UpdateWatch
with the original arguments after the double dash.

Credentials.handle runs on the account worker under ftll.backend.Backend.
Only the authenticated construct may call it. Send its reply directly on
that link. Never put a credentials.export reply or a sign-in URL into a
receipt. Call scan after applying and every 30 seconds. Send its reports
over the same live link, then acknowledge each reply. On sign-in completion
send capture reports, then call captured after all received Kept.

machine_immediate(db,call,limit,now) runs before dispatch on the state owner.
Supply SatelliteServices with a shared mutex holding Equipment.open(config).
The layer handles local loadouts and accounts. Apply bundles needing missing
blobs after Loadout.fetch runs on a link worker. The keychain service is
not shareable, so external password settings need Loadout.apply on a
keychain worker. Call configure before restarting the server and restarted
after it succeeds. No restart scheduler yet.
