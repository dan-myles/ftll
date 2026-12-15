# Secrets: kept by reference

Status: built (K2, 2026-12-14 and 15): the interface (#9), the operator vault and the opt-in
Deadbolt adapter (#13), and the commander's wiring, protocol 99's `secret.*` and Settings › Secrets
(#35). K3 (2026-12-15) replaces the keychain default with the **FTLL Vault** (§8): FTLL's own store,
opened unattended, used by reference by any agent while the commander is up. Its threat model is
§8.3.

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

- `scheme` is the kind of store: `vault` (the FTLL Vault, the default), `keychain`, `file`, `helper`
  (the operator's vault), `deadbolt` or `memory` (tests). A reference resolves only in a store of its own scheme.
- `name` is the secret's name in that store, for example `provider/boat/api-key` or a loadout's
  `GITHUB_TOKEN`. It uses ASCII letters, digits and `._-/`, and has no `..`.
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
| **FTLL Vault** | `vault` | Through `ftll export`, sealed under its passphrase | **The default** (§8) |
| OS keychain | `keychain` | No | The default before the Vault; its secrets are copied into the Vault |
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
- A Boat key stays on the commander. A worker that needs a secret gets only the values named
  in its command, over its authenticated link (§8.4). Provider accounts use the separate
  [BYOK path](BYOK.md).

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

## 8. The FTLL Vault (K3)

The user, 2026-12-15: "i dont like deadbolt, should be our own homegrown solution of securing
secrets please that is very secure LIKE deadbolt but doesnt need reauthing etc, if commander is up
we can store/use secrets on ANY agent!"

The Vault is the commander's default store (`vault` scheme). It is FTLL's own, held by the
commander, opened with no passphrase whenever the commander starts, and never prompts. Agents on any
machine use its secrets by reference while the commander is up, and the model never sees a value.
That is the user's decision, and it gives up two things the keychain and Deadbolt had: a passphrase
or OS prompt before first use, and the keychain's per-app access list. Both are stated in the
threat model below.

### 8.1 At rest

Everything the Vault keeps is in one folder, `<commander data>/vault/` (mode 0700):

| File | Holds | Mode |
| --- | --- | --- |
| `key` | The vault's id (16 random bytes) and its master key (32 random bytes), hex | 0600 |
| `vault.sqlite` | One row per secret: name, version, scope, created and updated times, nonce, ciphertext | 0600 |

- **Cipher.** XChaCha20-Poly1305 from RustCrypto's `chacha20poly1305`. That crate was audited by
  NCC Group (2020), and FTLL uses its `Aead` API as is. Each seal draws a fresh random 24-byte
  nonce from the OS. XChaCha's 192-bit nonce means random nonces never repeat in practice, so
  there's no counter to keep and no state to lose in a crash.
- **Key separation.** The master key never seals anything itself. The sealing key is
  HKDF-SHA256(master key, salt = vault id, info = `ftll vault v1 seal`), from `aws-lc-rs`, which
  FTLL already uses.
- **Binding.** The additional data of every seal is `ftll-vault/1`, the vault id, the secret's name,
  its version and its scope. A row edited on disk doesn't open: its value moved to another name, its
  version or scope rewritten. The vault fails closed and says the row was tampered with. Setting a
  scope makes a new version. A **whole** older row put back opens, because it is a genuine earlier
  seal, so the vault also refuses a row older than a reference it has handed out ("rolled back").
  Someone who can write the vault's file could still put back the old row of a secret whose newer
  reference nobody holds. That someone is a process running as the commander's user, which can read
  the key anyway (§8.3).
- **Aliases** (§8.6) carry an HMAC-SHA256 tag under a key derived from the master key. An alias
  written outside FTLL doesn't count.
- **Deleted is gone.** SQLite's `secure_delete` overwrites freed pages, so a rotated or removed
  value's ciphertext doesn't linger in the file or in an export's copy of it.
- **What isn't secret.** A secret's name, label, owner, scope and times are stored in the clear,
  and so is the length of its ciphertext, which reveals its value's length.
- **The key file is written once,** to a temporary file opened exclusively, synced, hard-linked into
  place (a link never replaces a key that's already there), and the folder synced. A missing key
  is made again only when no secret is sealed yet. With secrets sealed, the vault refuses, so keys
  are never mixed. The vault also refuses a key file or folder that other users can read (with the
  `chmod` that fixes it), that another user owns, or that is a symbolic link. It never falls back.
  It reads mode bits, not access-control lists, so an ACL granting others read access isn't caught.
- **Backups and exports.** The nightly backup copies the databases only, so it holds references and
  no vault. `ftll export` carries the vault so a move keeps its secrets. `vault.sqlite`, already
  sealed, goes as an entry. The key file goes only inside the bundle's `secrets.sealed` entry:
  AES-256-GCM under a key derived from the export's passphrase, the same way the loadout key and
  the commander's identity already travel. A bundle without the passphrase opens no secret. On
  macOS the vault folder is excluded from Time Machine (`tmutil addexclusion`), so a Time Machine
  disk never holds the key beside the vault.
- **In memory.** Values are `SecretValue` (zeroed on drop, no `Debug`, `Display`, `Clone` or
  `Serialize`). The master and sealing keys are zeroed on drop too.

### 8.2 Why a key file, and not the keychain or the Secure Enclave

| Option | Prompts | Survives an update | Unattended (SSH, headless, Linux) | Same-user processes |
| --- | --- | --- | --- | --- |
| Keychain, default access list (today's sealer and keychain store) | On first use by each build | **No:** FTLL is ad-hoc signed, so the list trusts the binary's code hash, and every update asks again | No: a locked login keychain refuses | Asks the user first |
| Keychain, open to any app | Never | Yes | No: a locked login keychain refuses | Read freely |
| Secure Enclave key (CryptoKit) | Never | Yes | Yes | Can ask the Enclave to unwrap |
| **0600 key file** | **Never** | **Yes** | **Yes** | **Read freely** |

The keychain with its default access list is what made FTLL ask again after each update, so it
can't be the default. A keychain item open to any app protects nothing a 0600 file doesn't against
another process running as the user. It adds encryption under the login password, at the cost of
failing whenever the login keychain is locked (an SSH session, a headless Mac), which would be a
prompt or an outage. The Secure Enclave's useful property is that a copied key blob is useless on
another Mac. Reaching it from Rust needs Swift or Objective-C glue, and this workspace keeps its
single `unsafe` exception for video. It's listed as later hardening (§8.6). The key file is the
only option that meets all three of the user's conditions on macOS and Linux alike.

What the key file relies on is disk encryption: **FileVault** on macOS, LUKS or similar on Linux.
(A `ftll doctor` check that warns when it's off is later work, §8.6.)

### 8.3 Threat model

**What the Vault protects against**

- **A lost or stolen disk** with FileVault or LUKS on. The key and the rows are in the encrypted
  volume.
- **Another user on the same machine.** Both files are 0600 in a 0700 folder.
- **A leaked backup or export.** A nightly backup holds no vault. An export holds the vault's key
  only sealed under its passphrase. Time Machine is told to skip the vault folder.
- **Accidental disclosure.** FTLL scrubs direct command and build output before writing a log
  or returning a result. The issue reporter checks current values and common token formats.
- **A satellite's disk.** The satellite never gets the vault or its key. FTLL keeps command
  environments in memory. The command itself has the user's filesystem and network access.
  Use a separate value for an external OpenCode server's password. That setting explicitly
  stores its password in the satellite keychain for startup.
- **The relay.** Values cross only inside the iroh link's encryption. The relay forwards ciphertext.
- **A tampered vault file.** A row edited, moved, rolled back or rescoped doesn't open (§8.1).
- **A revoked machine,** from then on. Revoking a satellite closes its link, so it gets nothing
  new. Whatever it already received, it may have kept: rotate those secrets. The audit records
  which machines the commander authorized (§8.5).

**What it does not protect against**

- **Code running as the commander's user on the commander's machine.** It can read the key file and
  the vault, as it could read a keychain item open to any app, or Deadbolt while unlocked. On
  `ftll up`, the commander's own agents run as that user. Their shell can read the key file
  directly. FTLL's permission policy keeps agents out of the data folder, but that guards against
  mistakes, not against an agent set on reading it. A commander whose agents mustn't reach the key
  should run on its own host, or as its own OS user, with satellites elsewhere (`docs/HEADLESS.md`).
- **An agent that means to leak a secret it may use.** Any agent may run a command with a secret
  injected; that is the user's ask. Scrubbing catches the value and its common encodings in output.
  A command can still transform it some other way, or send it over the network. Scopes (§8.4)
  narrow which agents may use which secret. A secret used by an agent that went wrong must be
  rotated.
- **A disk without full-disk encryption.** With FileVault or LUKS off, whoever holds the disk holds
  the key file next to the vault.
- **Memory.** A value is in the commander's memory while it's used, and in the child process's
  environment on the satellite while that child runs. A root user, or a debugger running as the
  same user, can read it there.

### 8.4 Use

Set a value with `ftll secret set DEPLOY`. The CLI reads it from standard input or a hidden prompt.
An agent in a thread can call `ftll_secret` with either of these arguments.

```json
{"action":"list"}
```

```json
{"action":"run","env":{"TOKEN":"secret:DEPLOY"},"command":"./deploy --check","timeout":60}
```

`list` returns the names and scopes allowed in this thread. If `more` is true, pass the last name
as `after`. The agent never receives a value through this API. A provider reference such as
`provider/boat/api-key` stays private. Only a loadout name backed by a current Vault reference
qualifies.

`run` starts a shell in the thread's checkout. The default timeout is 60 seconds and the maximum
is 600. Unless the thread has full access, the Inbox asks the user to approve this one command
and its named variables. A build grant applies only to builds.

`ftll_build` takes the same references in `env`. The queue stores the references. After syncing
the checkout, the assigned host asks for the environment by build ID on its live link. The
commander checks the assignment, cancellation and caller again. A build with secrets can't
publish artifacts. Run packaging as a separate build.

The commander sends values over the authenticated satellite link. An iroh relay sees ciphertext.
No live commander means no new command environment. The satellite combines both output streams
in memory and masks the literal values, JSON escapes, base64, hex and percent-encoded forms.
FTLL withholds output over 1 MiB and limits a direct reply to 10 KiB of scrubbed text. A command
can still write a file, send data elsewhere or print a different encoding (§8.3).

**Scopes.** Empty lists allow the fleet. Each nonempty list must match the thread's project ID,
the machine running the command or build, or the agent kind (`commander`, `pm`, `captain` or
`worker`). FTLL derives these from the link, the thread mirror and the build queue. An admin
uses `secret.set_scope` to change the policy. Rotation preserves it.

**Shared servers.** An MCP server in a loadout runs under the machine's shared OpenCode service.
An authorized machine receives the values in `config.apply`. The service holds them in its
environment until it restarts when idle. It can keep running while disconnected. A project or
agent-kind restriction withholds that secret from shared services. A commander catalog server
gets its environment or headers when the commander resolves the entry. FTLL suppresses local
stderr for these entries and checks MCP replies for the values before returning them.

### 8.5 Lifecycle and audit

- `ftll secret set NAME` and Settings › Secrets with the Vault selected add or replace an
  environment name. A changed value advances the version. If the commander stops between
  writing the vault and recording the reference, delivery refuses a version mismatch. Set
  the value again to finish the change.
- `ftll secret rm NAME` revokes future use. It cannot recall a value already sent to a process.
  Rotate it at its provider. A migrated file copy is removed. The macOS keychain original stays
  because deleting it can prompt.
- `ftll export` seals the vault key under the export passphrase. `ftll import` restores the vault,
  its policies, references and audit.
- `secret.policy` needs read access. It returns the scope and the last 100 uses of that name,
  including after revocation. The commander records the time, action, machine and, for jobs,
  thread, project and agent kind. It stores no shell text, output or value in the audit.
  A record means the commander authorized delivery. It cannot prove the child started.
- The commander commits the audit and the dispatch claim together before sending a command or
  build environment. A retry of a finished call gets the saved, scrubbed answer. If the reply
  was lost, the claim prevents a second launch. Check the command's effects before starting
  another one.

### 8.6 Migration, and what goes

- On the first start with the Vault, the commander copies every secret its keychain store holds into
  the Vault, and leaves the keychain entries in place. Each old secret is tried **once**. A keychain item an
  earlier FTLL build wrote may ask once, because of the code-hash rule in §8.2. If the read is
  denied, it isn't asked again: Settings › Secrets lists it to set again. When the Vault already
  holds that name with another value, the old reference isn't pointed at it. It's listed too. Existing references keep working. Boat's key, for example, is `keychain:provider/boat/api-key`.
  The Vault answers a `keychain` or `file` reference by name once it has copied that name
  (`SecretStore::accepts`). New references are made as `vault`.
- The commander tries the old loadout key once before starting services. A successful migration
  replaces the old ciphertext with a reference. A missing key or conflicting value leaves the
  old row sealed and unusable. Set the affected name again to supply the intended value.
- Secrets in Deadbolt or an operator vault aren't copied: FTLL can't read them without that vault.
  Settings › Secrets asks to enter them again, or to import them through the helper while it's
  unlocked.
- **Deadbolt goes.** It's no longer offered in Settings or documented as an option. The operator
  vault helper stays as an advanced choice, for those who want 1Password or similar to hold the
  values.
- **Later hardening, not built:**
  - `ftll doctor` warning when FileVault or disk encryption is off on the commander.
  - A Secure Enclave–wrapped master key on Macs, through a small signed helper, so a copied key file
    is useless elsewhere.
  - Agents run as their own OS user on the commander's machine, so their shells can't read the key.

### 8.7 Security review (2026-12-15)

An independent reviewer (Claude Opus 5.5, high effort) attacked the core before it merged. It found
nothing critical, two high findings and several medium ones. What was done with each:

| # | Finding | Outcome |
| --- | --- | --- |
| 1 | A whole older row put back opens, undoing a rotation, a scope change or a delete | **Fixed in part.** A row older than a reference handed out is refused, and a scope change makes a new version. Someone who can write the vault file can still restore a row nobody holds a newer reference to. Rejected beyond that: that writer is a same-user process, which can read the key anyway (§8.3). Documented in §8.1. |
| 2 | Someone holding a bundle, without its passphrase, could splice in an older export's vault database | **Fixed.** The database's SHA-256 is sealed with the key, and import refuses a mismatch. Tested by doing the splice. |
| 3 | Unauthenticated alias rows; a migration conflict handed an old reference the vault's other value | **Fixed.** Aliases carry an HMAC. A conflicting value is refused and listed. |
| 4 | Rotated and deleted ciphertext stayed in free pages, and in exports | **Fixed:** `secure_delete`. |
| 5 | A missing key file was silently replaced while secrets were sealed | **Fixed.** Refused, and the folder is synced after the key is linked. |
| 6 | Migration could ask for the keychain at every start | **Fixed in part.** Each secret is tried once, ever, so at most one prompt per item written by an older build, at the upgrade. A read with no UI at all needs keychain calls this workspace doesn't make. |
| 7 | Revoke left a migrated secret's original copy | **Fixed for the file store.** Keychain entries stay, because deleting them can prompt. Documented, with "rotate at the provider". |
| 8 | An imported vault wasn't excluded from Time Machine | **Fixed.** The exclusion is set at every open. |
| 9 | The permission check read mode bits only | **Fixed in part.** It now also refuses another owner and a symbolic link. ACLs aren't read. Documented. |
| 10 | Docs claimed more than the code | **Fixed:** doctor's FileVault check is listed as later, the loadout migration is in PR 2, the key is "linked" rather than "renamed", and §8.1 says what's stored in the clear. |
| 11 | `list` and `scope` trusted the scope column | **Fixed.** Both read the scope only from a row that opens. |
| 12 | `Store::Vault` changed the protocol | **Fixed:** `PROTOCOL_VERSION` goes up at merge. |
