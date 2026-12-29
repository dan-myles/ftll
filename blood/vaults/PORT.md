# Construct vaults

| Rust commander | Blood | Remaining |
| --- | --- | --- |
| secrets.rs | secrets.blood, commands.blood | previous helper host |
| secrets/delivery.rs | delivery.blood, revisions.blood | build integration. An interrupted rotation requires an explicit unconditional set |
| secrets/tool.rs | agent.blood, tool.blood resolve thread identity, approve and dispatch once | tools registration, approval polls while pending |
| loadout/seal.rs | seal.blood, migrate.blood | host startup registration |

Register subject() alongside the config subject. Pass a Use resolved by the
host from the authenticated link and current thread at execution time to
dispatch. Never accept Use from tool arguments. Wipe the returned environment
with clear_environment. The service uses the libsodium archive supplied by
ftll.secrets. AES-GCM requires CPU support and fails closed if unavailable.

Route secret commands through ftll.loadouts.serve_secrets to push published revisions.
At startup call migrate(db, dir) before accepting requests. It returns the
names skipped after a failed migration, without their values. Pass the
registered caller and the current transfer holder to agent resolution.
