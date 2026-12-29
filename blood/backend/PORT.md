# Backend

| ftll-backend | Blood |
|---|---|
| Cargo.toml | package.blood |
| src/lib.rs | types.blood for capabilities, session inputs, prompts, IDs and failures. events.blood carries all event variants and the channel sink. service.blood defines Backend. All 31 operations are declared. Blood layers implement each operation directly, replacing the unsupported macro. |
