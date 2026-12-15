# Secrets: kept by reference

Status: built (K2, 2026-12-14 and 15): the interface (#9), the operator vault and the opt-in
Deadbolt adapter (#13), and the commander's wiring, protocol 99's `secret.*` and Settings › Secrets
(#35). Delivering job-scoped values to workers (§5) is a proposal, not built.

The user, 2026-12-14: "build a backend-neutral secret-reference interface with a supported
user-owned vault path that survives a commander move", and later: "use a commander-owned vault as
the source of secrets; keep the scoped Boat API key on the commander, and don't sync the whole
vault to satellites".

## 1. The rule

A secret FTLL keeps for itself, like a provider's API key, lives in a **secret store** that the
commander owns. Everything else holds only a **reference**: the commander's SQLite, backups, the
wire and the relay. A reference names a secret but never contains it. No store is ever synced to
satellites, VMs or clients.

```text
SecretRef { scheme, name, version, metadata { label, owner, created_ms, updated_ms } }
```

- `scheme` is the kind of store: `keychain`, `file`, `helper` (the operator's vault), `deadbolt` or
  `memory` (tests). A reference resolves only in a store of its own scheme.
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
locked: run `op signin`"). Callers show that message and pause what needed the secret. They never
fall back to another store or a cached copy. The keychain store doesn't use the device keychain's
quiet fallback to a file: if the keychain fails, the call fails.

## 3. Stores

| Store | Scheme | Survives a commander move | Use |
| --- | --- | --- | --- |
| OS keychain | `keychain` | No | The default on one machine |
| 0600 file | `file` | No | Tests, and `FTLL_KEYCHAIN=file` on headless boxes |
| Operator vault | `helper` | Yes, once the operator authorises the new commander | **The supported portable path** |
| Deadbolt | `deadbolt` | Yes, once the new commander is approved into the vault | Opt-in, alpha (§5) |
| Memory | `memory` | No | Tests: lock it, make it unavailable or revoke it on demand |

## 4. The operator vault (`ftll-secret-helper/1`)

The operator names a program, and FTLL asks it for one secret at a time. This is the shape of git's
credential helpers and the AWS CLI's `credential_process`: well understood, already audited on
the vault's side, and FTLL needs no crypto of its own. The operator plugs in the vault they
already trust: 1Password's `op`, `pass`, Bitwarden's `bw`, Deadbolt's CLI, or a hardware-backed
store.

The settings hold only the program and its arguments (`argv`, run without a shell). FTLL runs
`<argv...> <verb>` with one JSON line on stdin:

| Verb | stdin | Does | stdout |
| --- | --- | --- | --- |
| `get` | `{"protocol":1,"name":…}` | prints the value | `{"value":"…"}` |
| `put` | `{… ,"value":"…"}` | files a new secret; exit 5 if taken | — |
| `rotate` | `{… ,"value":"…"}` | replaces an existing value; exit 2 if absent | — |
| `erase` | `{"protocol":1,"name":…}` | forgets it; absent is fine | — |
| `status` | `{"protocol":1}` | can this commander use the vault now? | — |

Exit codes: 0 done, 2 not found, 3 locked, 4 this commander isn't authorised (never was, or was
revoked), 5 exists, anything else a failure. The first line of stderr goes into the error the
operator sees, so a helper must never print a value there. Every call has a 30 s deadline and
256 KiB of output at most. Values go over stdin and stdout, never argv or the environment.

A helper for 1Password, as an example. It needs `op` signed in on the commander, through a
service account or the desktop app's integration:

```sh
#!/bin/sh
# ftll-op-helper: FTLL secrets as items in the 1Password vault "FTLL".
verb=$1; req=$(cat); name=$(printf '%s' "$req" | jq -r .name)
case $verb in
  status) op vault get FTLL >/dev/null 2>&1 || { echo "run op signin" >&2; exit 3; } ;;
  get)    v=$(op read "op://FTLL/$name/credential" 2>/dev/null) || exit 2
          jq -nc --arg v "$v" '{value:$v}' ;;
  put)    op item get "$name" --vault FTLL >/dev/null 2>&1 && exit 5
          printf '%s' "$req" | jq -r .value | op item create --vault FTLL --category "API Credential" \
            --title "$name" "credential[password]=-" >/dev/null ;;  # adapt to your op version
  rotate) op item get "$name" --vault FTLL >/dev/null 2>&1 || exit 2
          printf '%s' "$req" | jq -r .value | op item edit "$name" --vault FTLL "credential=-" >/dev/null ;;
  erase)  op item delete "$name" --vault FTLL >/dev/null 2>&1; exit 0 ;;
esac
```

(Check how your `op` version takes a field value from stdin. A value must never go in argv.)

**Unlock material.** FTLL never holds the vault's passphrase or identity. For unattended use
(a commander that restarts at night), the operator chooses how the vault unlocks: a service-account
token in that machine's OS keychain, their vault's own agent, or a hardware key. That's the
helper's business, set up where the operator can see it. FTLL never writes it anywhere.

### Moving the commander

`ftll export` / `ftll import` and the transfer path already carry the commander's database, which
holds the references and nothing else. The new commander then shows each reference's status:

> This commander can't read 3 secrets: authorise it on your vault.
> `provider/boat/api-key` (Boat API key), `…`. Your vault says: "commander new isn't authorised:
> run …".

The operator authorises the new commander **on the vault's side**: a new 1Password service-account
token on that machine, `deadbolt approve`, or whatever their vault uses. Then they revoke the old
one there. FTLL never authorises a commander itself, and never authorises workers. Keychain and
file references don't survive the move, and the page lists them as "set again on this machine".

## 5. Deadbolt: evaluation and adapter

Deadbolt ([anomalyco/deadbolt](https://github.com/anomalyco/deadbolt), MIT) is a local-first password
manager. Each device holds a full copy of the vault, devices sync directly over iroh, and a new
device joins by pairing from one that already has the vault. Its README calls it alpha, with no
stable release.

**Method.** Real runs of `deadbolt 0.0.0-dev-198` (build `e0a069ea0cfd`, npm `@deadbolt/cli`,
macOS arm64) in throwaway homes (`DEADBOLT_HOME`, `XDG_*`, `HOME`). Fake passphrases, fake canary
values, no accounts. Two devices paired through Deadbolt's default n0 relays. The docs were read at
`dev` (2026-12-12). The build's commit isn't on the public `dev` branch, so where the docs and the
build differ, both are recorded.

| Question | The docs say | Observed (dev-198) |
| --- | --- | --- |
| Locked | Every resolve fails `locked`, exit 3 | Yes: `error: locked: run \`deadbolt unlock\``, exit 3, even with `DEADBOLT_PASSPHRASE` set |
| Restart | Stopping the daemon locks the store | Yes: after `debug daemon stop`, the next call starts a locked daemon. Unlocking needs the passphrase (`DEADBOLT_PASSPHRASE` or `--passphrase-stdin`). Touch ID and "With this Mac" are macOS-only and reset on reboot |
| Idle lock | `unlock_timeout` 10 min by default; resolves don't count as use | Yes: at `unlock_timeout = "5s"` with a read every second, reads succeeded for 6 s and then failed locked. `"never"` stayed open. `lock_on_sleep` and `lock_on_screen_lock` default to true |
| Same-user access | While unlocked, any process running as the user can read | Yes: an unrelated same-user process read the value with no prompt. Every resolve was recorded in `deadbolt activity`, with its caller chain and no value |
| `deadbolt run` taint | The command and its descendants are refused everything but `status` | **Not observed**: a `deadbolt read` started inside `deadbolt run` (with and without `--env`) got the value, exit 0 |
| Pairing | `devices add` on a member shows a code; `join <code>` on the new device | The build reverses it: `join` on the new device shows a code, and `approve <code>` on a member admits it. One action each, and the code works once |
| Rotation | Sync is direct between devices | `set` on one device; the other read the new value 1 s after `sync` |
| Revocation | `Remove` rotates to a new epoch; it can't erase what the removed device already decrypted | Yes, and more: the removed device's **local read still returns its last copy, exit 0**, and its own device list still shows it as a member. Only its `sync` fails: "membership rejected by peer: not a member" |
| Delete | — | `rm` is a soft delete (`restore` brings it back), and values stay in the vault's append-only history |
| Recovery | A 24-word recovery kit per vault | No CLI command shows or uses it in dev-198, and `init` prints none |
| Dedicated vault | — | A device can hold several vaults (`init ftll` on a member). A commander can be approved into `ftll` alone, never the operator's personal vault |

The design doc also describes the parts not exercised here: signed `DBF2` frames, epoch keys
wrapped per device, an Argon2id-sealed local root with optional Secure Enclave unlock, optional
blind HTTP remotes, and a broker (`run --broker`, `ask`). The broker hides a token from the command
but still grants its API authority. Its path scopes can't constrain GraphQL or RPC APIs, and its
docs say there is no per-request activity record yet. `run`'s output masking catches accidents,
not a command that means to disclose a value. None of it has been independently audited as far as
the docs say, so FTLL doesn't assume it has.

**What that means for a commander.**

- **Unattended restart: not by itself.** After a restart the vault is locked until someone unlocks
  it. A commander that must come back alone needs an unlock source the operator chooses: the
  passphrase in that machine's OS keychain, used through `deadbolt unlock --passphrase-stdin`
  (`DeadboltStore::unlock`). That is an explicit setting, never a default. FTLL never reads
  `DEADBOLT_PASSPHRASE` and scrubs it from every call. The operator also needs
  `unlock_timeout = "never"` and both lock-on settings off, or the vault locks under the commander.
- **Isolation is weaker than the keychain where agents share the user.** On an `ftll up` machine,
  agents run as the same OS user as the commander. While the vault is unlocked, an agent's shell
  can run `deadbolt read`, and the taint that should stop that didn't in this build. The macOS
  Keychain, by contrast, gives an item only to the program that filed it unless the user allows
  another. So Deadbolt suits a commander whose agents run as another user or on other machines
  (a dedicated commander host), or an attended one where the operator accepts that exposure.
- **Revocation needs a rotation.** A removed commander keeps reading its last copy locally. The
  adapter syncs before each resolve and refuses when a peer says "not a member". An offline or
  partitioned commander can't learn that it was removed, though. After removing a commander,
  rotate the real key at its provider. The UI says so.
- **Authorising a new commander** is Deadbolt's pairing: `deadbolt join` on the commander, then
  `deadbolt approve <code> --vault ftll` on the operator's device. That is the explicit,
  per-commander step the brief asks for, and workers never join.
- **Recovery** rests on the operator's other devices for now, because the CLI has no recovery kit.

**Verdict.** Feasible as an **opt-in, alpha** backend for an attended commander, or one whose
agents don't run as its user, in a vault set aside for FTLL. It isn't the supported default, and
it isn't required: the operator vault (§4) stays the documented path, and Deadbolt's own CLI can
also sit behind a helper. FTLL's trust and identity don't depend on Deadbolt. Its daemon and iroh
stack run beside FTLL's, and FTLL never links its crypto.

The adapter (`ftll_secrets::deadbolt::DeadboltStore`) maps Deadbolt's exits and messages to the
typed errors: 3 → locked, 4 → refused, "not set up", "no vault named" or "not a member" → not
authorised. Each secret is an `api` item `ftll/<name>` with its value in `credential`.

### Adapting Deadbolt's architecture instead

The user asked that, if Deadbolt itself isn't a good fit, FTLL copy or adapt its architecture to
suit the commander and satellite model. These parts carry over without inventing crypto:

- **Membership is explicit and per device.** A commander is admitted by a member, with a one-time
  code, into a vault set aside for FTLL. FTLL's own pairing already works this way for machines
  and apps, so a new commander would be paired like a device (`ftll pair`, F1). FTLL doesn't need
  Deadbolt's identity for it.
- **Removal rotates forward, not back.** Like Deadbolt, a removed commander can't be made to
  forget what it held. FTLL's answer is the same: remove it, then rotate the real keys.
- **Values move only to where they're used.** The commander resolves a secret and uses it itself
  (the Boat key, for one HTTP call). Where a worker must have a value (a job's env), the proposed
  cross-machine design delivers only values the job names explicitly, scoped to the job,
  short-lived where the provider allows, over the authenticated link to that worker. The value is
  never stored there, and is rotated after loss. A job can still read or leak its own env.
  Cross-machine delivery and headless unlock aren't built or verified yet. Today the only value
  that reaches a satellite is an agent's provider key, on the existing BYOK path (`docs/BYOK.md`).

Copying Deadbolt's sync crypto (epoch frames, per-device key wrapping) into FTLL would be the
biggest piece of new crypto in the project, from an unaudited alpha. If FTLL ever needs a vault
that syncs between commanders, it should take Deadbolt's code with its MIT notice and have it
reviewed, not rewrite it. For now, nothing calls for that: one commander owns the vault, and the
operator's own vault or Deadbolt carries it through a move.

## 6. Tests (all fake credentials)

`cargo test -p ftll-secrets --test it`:
- `contract::every_store_keeps_the_contract`: memory, file and (in `helper::`) the operator vault.
  Rotation keeps the reference, references never hold the value, foreign references are refused,
  delete is idempotent.
- `contract::a_shut_store_fails_closed_with_a_clear_message`: locked, unavailable and not
  authorised, for every call.
- `helper::a_moved_commander_resolves_once_authorised_and_a_revoked_one_cannot`: the commander
  move and revocation, through a fake vault.
- `helper::a_shut_vault_fails_closed`: locked, hung past the deadline, and a missing program.
- `deadbolt::deadbolt_serves_an_authorised_commander_and_refuses_a_removed_one` (ignored; needs
  `FTLL_DEADBOLT_BIN`): the same contract, then pairing, lock, unlock and removal, against a real
  `deadbolt`.

`cargo test -p ftll-commander --test it secrets::`: a real commander with a satellite linked, the
app as a client and a fake vault. The app switches stores and sets a secret (a second set rotates
it). A locked vault fails closed for the page, a set and a caller's resolve. The commander is
exported as a move, revoked on the vault and imported: the moved commander lists its secrets as
unreadable with the vault's own hint, resolves once authorised, and shows a keychain secret as kept
elsewhere. A canary value is in no reply and in no file under either commander's folder, the
satellite's folder or the export bundle.

`cargo test -p ftll-ui --lib settings::tests::secrets`: the page's value field is secure, sent once
and wiped before any answer; a stale answer never replaces a newer one; Remove takes two presses.

## 7. The commander and the page

- The operator's choice of store is a row in the `secrets` subject, so it moves with the database.
  Every reference made through `Commander::secrets()` is recorded there (never a value), which is
  how the page and a moved commander know what to list.
- `secret.overview` needs `read`; `secret.use_store`, `secret.set` and `secret.remove` need
  `admin`. `secret.set` carries a value, so it goes on a live link only and is excluded from MCP.
  Agents can read the page's names and states through `ftll_account` (`secrets`).
- Settings › Secrets shows the store and its status. When the store refuses this commander, the
  bracketed waiting card shows how many secrets it can't read and how to authorise it there. Each
  secret is listed with its state, and a secret kept elsewhere gets a caption saying where. Replace
  uses a secure field; Remove takes two presses.
