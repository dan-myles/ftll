# Secrets by reference

FTLL Vault is the construct's default store. [Add a secret](#5-settings--secrets) in Settings
or run `ftll secret set NAME`. See [Use](#84-use) for agent commands and the
[threat model](#83-threat-model) for what the Vault protects.

## 1. The rule

A secret FTLL keeps for itself, like a provider's API key, lives in a **secret store** that the
construct owns. Everything else holds only a **reference**: the construct's SQLite, backups, the
loadout and event log. A reference names a secret but never contains it. No store is ever synced to
satellites, VMs or clients.

```text
SecretRef { scheme, name, version, metadata { label, owner, created_ms, updated_ms } }
```

- `scheme` is the kind of store: `vault` (the FTLL Vault, the default), `keychain`, `file`, `helper`
  (the operator vault), or `memory` (tests). A migrated reference can also resolve in FTLL Vault (§8.6).
- `name` is the secret's name in that store, for example `provider/boat/api-key` or a loadout's
  `GITHUB_TOKEN`. It uses ASCII letters, digits and `._-/`, and has no `..`.
- `version` starts at 1 and goes up with each rotation. The scheme and name stay the same, so
  whoever holds the reference keeps working, and an older version resolves to the newest value.
- `metadata` is for lists and audits. It holds nothing derived from the value: no prefix, suffix,
  hash or length.

## 2. The interface (`native/crates/ftll-secrets`)

`SecretStore` is a synchronous, object-safe trait with `resolve`, `put` (create only), `rotate`,
`delete` (idempotent) and `status`. Every call may block, so async code calls it from
`spawn_blocking`. The construct's store is `Commander::secrets()`.

Values are `SecretValue`: zeroed on drop, `Debug` prints `SecretValue(redacted)`, and there is no
`Display`, `Serialize` or `Clone`. Reading one takes an explicit `expose()`. Keep those call sites
few, and never log or persist what they return.

**Fail closed.** A store that is locked, unreachable, or that doesn't trust this construct answers
`Locked`, `Unavailable` or `NotAuthorized`, with a message a person can act on ("the vault is
locked: run `op signin`"). Callers show that message and pause what needed the secret. They never
fall back to another store or a cached copy. The keychain store doesn't use the device keychain's
quiet fallback to a file: if the keychain fails, the call fails.

## 3. Stores

| Store | Scheme | Survives a construct move | Use |
| --- | --- | --- | --- |
| **FTLL Vault** | `vault` | Through `ftll export`, sealed under its passphrase | **The default** (§8) |
| OS keychain | `keychain` | No | The default before the Vault; its secrets are copied into the Vault |
| 0600 file | `file` | No | Tests, and `FTLL_KEYCHAIN=file` on headless boxes |
| Operator vault | `helper` | Yes, once you authorise the new construct | Advanced option for provider keys |
| Memory | `memory` | No | Tests: lock it, make it unavailable or revoke it on demand |

## 4. The operator vault (`ftll-secret-helper/1`)

In Settings › Secrets › Advanced, enter a helper command to keep provider keys in 1Password,
`pass`, Bitwarden or another store. The helper handles one secret at a time.

The settings hold only the program and its arguments (`argv`, run without a shell). FTLL runs
`<argv...> <verb>` with one JSON line on stdin:

| Verb | stdin | Does | stdout |
| --- | --- | --- | --- |
| `get` | `{"protocol":1,"name":…}` | prints the value | `{"value":"…"}` |
| `put` | `{… ,"value":"…"}` | files a new secret; exit 5 if taken | — |
| `rotate` | `{… ,"value":"…"}` | replaces an existing value; exit 2 if absent | — |
| `erase` | `{"protocol":1,"name":…}` | forgets it; absent is fine | — |
| `status` | `{"protocol":1}` | can this construct use the vault now? | — |

Exit codes: 0 done, 2 not found, 3 locked, 4 this construct isn't authorised (never was, or was
revoked), 5 exists, anything else a failure. The first line of stderr goes into the error the
operator sees, so a helper must never print a value there. Every call has a 30 s deadline and
256 KiB of output at most. Values go over stdin and stdout, never argv or the environment.

Use a helper that passes values through pipes. Keep values out of command arguments, even
when formatting the JSON response. Keep credentials out of the helper command in Settings.

**Unlock material.** FTLL never holds the vault's passphrase or identity. For unattended use
(a construct that restarts at night), the operator chooses how the vault unlocks: a service-account
token in that machine's OS keychain, their vault's own agent, or a hardware key. That's the
helper's business, set up where the operator can see it. FTLL never writes it anywhere.

### Moving the construct

The export carries the references. Give the new construct access in the external vault, then
revoke the old construct's access there. Check Settings › Secrets for unreadable references.

The audit log records the host and time of each successful helper read, write, rotation
or deletion. A fingerprint of the helper command keeps each configuration's history
separate. The record contains no arguments or values. If the helper refuses the new machine,
Settings › Secrets shows the previous host and the local date of the last successful use.
Choose **Verify** to check access again and see recovery options. Checking access leaves
that record unchanged.

## 5. Settings › Secrets

Choose **Add secret** and enter an environment variable name and a value. Use up to 64 ASCII
letters, digits or underscores. Start with a letter or underscore. Use the name in a loadout as
`secret:NAME`. Provider keys such as `provider/boat/api-key` stay private to the construct.

By default, every agent on a paired machine can use a new secret. Select projects, machines or
agent kinds before saving to restrict the first use. Each row must match. Choose **All** to
clear a restriction. Project or agent restrictions also keep the value out of shared MCP servers.

- **Access** shows the current policy and the last 100 authorised uses, newest first. The times
  are UTC. Choose **Save access** to change the policy. If the secret changed since you opened
  it, reopen **Access** and review the current policy before saving again.
- **Replace** opens a masked field. Enter the new value and choose **Replace secret** to
  rotate it without changing its scope. Cancel or Escape clears the field.
- Press **Remove** twice to revoke future use.
  Rotate the credential at its provider if anyone could have kept a copy.
- Under **Advanced**, enter a removed secret's name and choose **View history** to see past uses.
- To return from a helper, choose **Use FTLL Vault**. Replace any unreadable provider keys here.
  The original copies stay in the other store.

## 6. Tests with fake Vault values

`cargo test -p ftll-secrets --test it`:
- `contract::every_store_keeps_the_contract`: memory, file and (in `helper::`) the operator vault.
  Rotation keeps the reference, references never hold the value, foreign references are refused,
  delete is idempotent.
- `contract::a_shut_store_fails_closed_with_a_clear_message`: locked, unavailable and not
  authorised, for every call.
- `helper::a_moved_commander_resolves_once_authorised_and_a_revoked_one_cannot`: the construct
  move and revocation, through a fake vault.
- `helper::a_shut_vault_fails_closed`: locked, hung past the deadline, and a missing program.

`cargo test -p ftll-commander --test it secrets::`: a real construct with a satellite linked, the
app as a client and a fake vault. The app switches stores and sets a secret (a second set rotates
it). A locked vault fails closed for the page, a set and a caller's resolve. The construct is
exported as a move, revoked on the vault and imported: the moved construct lists its secrets as
unreadable with the vault's own hint, resolves once authorised, and shows a keychain secret as kept
elsewhere. A canary value is in no reply and in no file under either construct's folder, the
satellite's folder or the export bundle.

`cargo test -p ftll-ui --lib settings::tests::secrets`: the page's value field is secure, sent once
and wiped before any answer; a stale answer never replaces a newer one; Remove takes two presses.

### Two satellites and a real model

Run [`scripts/e2e/vault.sh`](../scripts/e2e/vault.sh) with OpenCode and `shasum` on
`PATH`. The test reads `~/.ftll-coord/secrets/e2e-gateway.env` at run time. Only the
test process uses the gateway key. OpenCode saves accounts, so it gets a disposable token
for a loopback endpoint. The construct, satellites and desktop use temporary homes, data
folders and ports with `FTLL_KEYCHAIN=file`.

The test sets `FIXTURE` with `ftll secret set`. Each agent calls `ftll_secret run` with the
same reference. The command checks the value's SHA-256 digest and prints a marker for its
machine and version. It also echoes the value to stdout and stderr. The saved tool result
and the message sent to the model must each show the marker and two `[redacted]` entries.

On 2026-12-16 UTC, the commands on both satellites received the first value. After an
unattended construct restart, the command on sat-a received it again. Its first run after
rotation received the new value.
Three attempts launched nothing. The construct was offline for one, the scope excluded
sat-b for another, and the last followed revocation. The audit matched all four launches
by machine, project and thread. Settings › Secrets still showed all four after removal.
Neither value appeared in the live events, transcripts or model requests. After shutdown
the test scanned 55 files, including logs, checkouts and temporary folders, and found
neither value in plain text, base64 or hex.

## 7. The construct and the page

- The operator's choice of store is a row in the `secrets` subject, so it moves with the database.
  Every reference made through `Commander::secrets()` is recorded there (never a value), which is
  how the page and a moved construct know what to list.
- `secret.overview` and `secret.policy` need `read`. Changes need `admin`. The app sends
  `secret.create` and `secret.set` on a live link only. Neither is an agent tool.
- `secret.create` rejects a taken name, even when two clients add it at once. The first seal
  includes the initial scope. The construct publishes the reference only after the seal succeeds.
- The page discards the secure field on submit, cancel or navigation. A late policy response
  cannot change the next editor, even when it opens the same name.

## 8. The FTLL Vault (K3)

The construct opens the Vault at startup without a passphrase. This gives up the keychain's
per-app access list and first-use prompt. See §8.3 for how to isolate the construct.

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
  reference nobody holds. That someone is a process running as the construct's user, which can read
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
  the construct's identity already travel. A bundle without the passphrase opens no secret. On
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
  which machines the construct authorized (§8.5).

**What it does not protect against**

- **Code running as the construct's user on the construct's machine.** It can read the key file and
  the vault. On
  `ftll up`, the construct's own agents run as that user. Their shell can read the key file
  directly. FTLL's permission policy keeps agents out of the data folder, but that guards against
  mistakes, not against an agent set on reading it. A construct whose agents mustn't reach the key
  should run on its own host, or as its own OS user, with satellites elsewhere (`docs/HEADLESS.md`).
- **An agent that means to leak a secret it may use.** Any agent may run a command with a secret
  injected; that is the user's ask. Scrubbing catches the value and its common encodings in output.
  A command can still transform it some other way, or send it over the network. Scopes (§8.4)
  narrow which agents may use which secret. A secret used by an agent that went wrong must be
  rotated.
- **A disk without full-disk encryption.** With FileVault or LUKS off, whoever holds the disk holds
  the key file next to the vault.
- **Memory.** A value is in the construct's memory while it's used, and in the child process's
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
construct checks the assignment, cancellation and caller again. A build with secrets can't
publish artifacts. Run packaging as a separate build.

The construct sends values over the authenticated satellite link. An iroh relay sees ciphertext.
No live construct means no new command environment. The satellite combines both output streams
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
agent-kind restriction withholds that secret from shared services. A construct catalog server
gets its environment or headers when the construct resolves the entry. FTLL suppresses local
stderr for these entries and checks MCP replies for the values before returning them.

### 8.5 Lifecycle and audit

- `ftll secret set NAME` and Settings › Secrets with the Vault selected add or replace an
  environment name. A changed value advances the version. If the construct stops between
  writing the vault and recording the reference, delivery refuses a version mismatch. Set
  the value again to finish the change.
- `ftll secret rm NAME` revokes future use. It cannot recall a value already sent to a process.
  Rotate it at its provider. A migrated file copy is removed. The macOS keychain original stays
  because deleting it can prompt.
- `ftll export` seals the vault key under the export passphrase. `ftll import` restores the vault,
  its policies, references and audit.
- `secret.policy` needs read access. It returns the scope and the last 100 uses of that name,
  including after revocation. The construct records the time, action, machine and, for jobs,
  thread, project and agent kind. It stores no shell text, output or value in the audit.
  A record means the construct authorized delivery. It cannot prove the child started.
- The construct commits the audit and the dispatch claim together before sending a command or
  build environment. A retry of a finished call gets the saved, scrubbed answer. If the reply
  was lost, the claim prevents a second launch. Check the command's effects before starting
  another one.

### 8.6 Migration, and what goes

- On the first start with the Vault, the construct copies every secret its keychain store holds into
  the Vault, and leaves the keychain entries in place. Each old secret is tried **once**. A keychain item an
  earlier FTLL build wrote may ask once, because of the code-hash rule in §8.2. If the read is
  denied, it isn't asked again: Settings › Secrets lists it to set again. When the Vault already
  holds that name with another value, the old reference isn't pointed at it. It's listed too. Existing references keep working. Boat's key, for example, is `keychain:provider/boat/api-key`.
  The Vault answers a `keychain` or `file` reference by name once it has copied that name
  (`SecretStore::accepts`). New references are made as `vault`.
- The construct tries the old loadout key once before starting services. A successful migration
  replaces the old ciphertext with a reference. A missing key or conflicting value leaves the
  old row sealed and unusable. Set the affected name again to supply the intended value.
  If a private key already uses that name, remove the old loadout entry with `ftll secret rm NAME`,
  choose a new name for the agent secret and update its references. The private key stays private.
- The construct opens the Vault if an older build selected a retired store. FTLL keeps the
  references and asks you to replace the values. It does not run the retired program. A configured
  operator helper stays available. Switching to the Vault leaves its values in the external store.
- **Later hardening, not built:**
  - `ftll doctor` warning when FileVault or disk encryption is off on the construct.
  - A Secure Enclave–wrapped master key on Macs, through a small signed helper, so a copied key file
    is useless elsewhere.
  - Agents run as their own OS user on the construct's machine, so their shells can't read the key.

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
