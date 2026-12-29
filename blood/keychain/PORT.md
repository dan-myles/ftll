# Keychain

| ftll-keychain | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| src/lib.rs | keychain.blood, service.blood, security.c, keychain_tests.blood |

Provide Security, Fs, Env, Clock, Process and Random. open(data) honors FTLL_KEYCHAIN=file.
Use get_strict and set_strict for secrets and get and set for device tokens.
Wipe every returned byte vector. security.c bridges CFString constants and
owned Security.framework results on macOS. Linux uses secret-tool with a session bus and falls back to files when unavailable.
