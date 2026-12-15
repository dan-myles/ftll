# Secrets: kept by reference

Status: the interface is built (K2, 2026-12-14). The operator vault and the Deadbolt evaluation
come next, and their sections will be added here.

## 1. The rule

A secret FTLL keeps for itself, like a provider's API key, lives in a **secret store**. Everything
else holds only a **reference**: in the commander's SQLite, in backups, on the wire and on the
relay. A reference names a secret but never contains it.

```text
SecretRef { scheme, name, version, metadata { label, owner, created_ms, updated_ms } }
```

- `scheme` is the kind of store: `keychain`, `file`, `helper` (the operator's vault), `deadbolt` or
  `memory` (tests). A reference only resolves in a store of its own scheme.
- `name` is the secret's name in that store, for example `provider/boat/api-key`. It uses lowercase
  letters, digits and `._-/`, and has no `..`.
- `version` starts at 1 and goes up with each rotation. The scheme and name stay the same, so
  whoever holds the reference keeps working, and an older version resolves to the newest value.
- `metadata` is for lists and audits. It holds nothing derived from the value: no prefix, suffix,
  hash or length.

## 2. The interface (`native/crates/ftll-secrets`)

`SecretStore` is a synchronous, object-safe trait with `resolve`, `put` (create only), `rotate`,
`delete` (idempotent) and `status`. Every call may block, so async code calls it from
`spawn_blocking`. The commander's store is `Commander::secrets()`.

Values are `SecretValue`: zeroed on drop, `Debug` prints `SecretValue(redacted)`, and there is no
`Display`, `Serialize` or `Clone`. Reading one takes an explicit `expose()`. Keep those call sites
few, and never log or persist what they return.

**Fail closed.** A store that is locked, unreachable, or that doesn't trust this commander answers
`Locked`, `Unavailable` or `NotAuthorized`, with a message a person can act on ("the vault is
locked: …"). Callers show that message and pause what needed the secret. They never fall back to
another store or a cached copy. The keychain store doesn't use the device keychain's quiet
fallback to a file: if the keychain fails, the call fails.

## 3. Stores

| Store | Scheme | Survives a commander move | Use |
| --- | --- | --- | --- |
| OS keychain | `keychain` | No | The default on one machine |
| 0600 file | `file` | No | Tests, and `FTLL_KEYCHAIN=file` on headless boxes |
| Operator vault | `helper` | Yes, once the new commander is authorised | Planned (K2, next) |
| Deadbolt | `deadbolt` | Being evaluated | Opt-in, alpha |
| Memory | `memory` | No | Tests: lock it, make it unavailable or revoke it on demand |
