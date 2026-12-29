# Satellite machine services

| Rust source | Blood coverage and remaining work |
| --- | --- |
| transfer.rs | transfer.blood supplies transfer_subject(), refuse_moving() and commit_move() for freeze, thaw and release. Call commit_move on the state owner after stopping an interrupted run and cleaning up the released workspace. It owns the receipt transaction. Missing host routing, live run gate, Git cleanup, manifest, landing and abandon. |
| transfer/group.rs | Missing group history and worktree preparation. |
| credentials.rs, credentials/, loadout/, executor.rs | Missing account distribution, sign-in, loadout and executor. |
| trust.rs | trust.blood resolves pinned, paired QUIC and numeric loopback targets and constructs the authenticated hello. Missing host connection. ftll.link needs a MachineKey constructor for a 32-byte keychain seed. |
| settings.rs, manage.rs, manage/ | Missing trust, configuration and management. |
| update.rs | update.blood handles binary fetch, digest verification, signed release staging, update admission, startup markers, backup and launch. update_watch.blood runs the PID-checked watchdog and rollback. Missing CLI argument dispatch, host integration, handoff and release staging cleanup. |
| fleet, build, devices, baku, artifacts, visuals | Missing satellite routing and worker supervision. |

Use one UpdateGate on the state owner. Call enter before admitting work and
leave when it becomes visible in runs or builds. Call begin before preparing
a release or fetching a binary, cancel on preparation failure, and try_idle
before install. No network or process calls belong in the store transaction.
A successful install keeps admission closed until process exit. Call
update_registered after construct registration. The CLI supplies UpdateWatch
with the original arguments after the double dash.
