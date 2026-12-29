# Construct vaults

| Rust commander | Blood | Remaining |
| --- | --- | --- |
| secrets.rs | secrets.blood, commands.blood | migration and previous helper host |
| secrets/delivery.rs | delivery.blood, revisions.blood | caller resolution, recovery of interrupted cross-database writes and build integration |
| secrets/tool.rs | missing | tool routing |
| loadout/seal.rs | seal.blood | key migration |

Register subject() alongside the config subject. Pass a Use resolved by the
host from the authenticated link and current thread at execution time to
dispatch. Never accept Use from tool arguments. Wipe the returned environment
with clear_environment. The service uses the libsodium archive supplied by
ftll.secrets. AES-GCM requires CPU support and fails closed if unavailable.
