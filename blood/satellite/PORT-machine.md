# Satellite machine services

| Rust source | Blood coverage and remaining work |
| --- | --- |
| transfer.rs | transfer.blood supplies transfer_subject(), refuse_moving() and commit_move() for freeze, thaw and release. Call commit_move on the state owner after stopping an interrupted run and cleaning up the released workspace. It owns the receipt transaction. Missing host routing, live run gate, Git cleanup, manifest, landing and abandon. |
| transfer/group.rs | Missing group history and worktree preparation. |
| credentials.rs, credentials/, loadout/, executor.rs | Missing account distribution, sign-in, loadout and executor. |
| trust.rs | trust.blood resolves pinned, paired QUIC and numeric loopback targets and constructs the authenticated hello. Missing host connection. ftll.link needs a MachineKey constructor for a 32-byte keychain seed. |
| settings.rs, manage.rs, manage/ | Missing trust, configuration and management. |
| update.rs | Missing update drain, installation and rollback. |
| fleet, build, devices, baku, artifacts, visuals | Missing satellite routing and worker supervision. |
