# BYOK: accounts on the construct, on every machine

Status: built, 2026-12-10 (unit K1); see §7 for what was measured and decided on the way. It
replaced the "logins are not config" rule in `docs/COMMANDER.md` §2.6.

The user, 2026-12-10: "completely plan out BYOK that credentials obviously live on the construct,
(same with subs) and gives it to all your machines", and "we can sort of make our own way to store
credentials etc if we need to like t3 code and sync to machines not sure whats best, you decide and
ship it please".

## 1. What the user gets

- Add an account once, from the app or the CLI, on any machine: an API key, a subscription login
  (Claude Pro/Max, ChatGPT, GitHub Copilot) or a custom OpenAI-compatible endpoint (base URL + key,
  e.g. OpenRouter, a company gateway, a local server).
- Every machine in the fleet can use it right away. A new machine that joins gets every account in
  scope at link-up. Nothing is typed twice and no one runs `opencode auth login` on a machine.
- Several accounts per provider. One is active fleet-wide; a machine or a project can override it
  (U2's settings chain: everywhere, then machines, then projects). Switching is the user's choice
  only; no automatic rotation (standing decision).
- Sign out everywhere in one action. A revoked machine forgets every account.
- When a login dies (refresh refused, key rejected), one Inbox item says which account and offers
  "Sign in again". Threads that needed it show the same reason, not a raw provider error.

## 2. Decisions

1. **The construct's vault is the source of truth.** FTLL keeps its own credential store, like T3
   Code, rather than treating each machine's OpenCode store as truth. OpenCode on each satellite is
   a materialised copy that FTLL owns and reconciles.
2. **Reuse what's on main.** The vault is a new `credentials` migration subject on the construct,
   sealed with the existing `loadout/seal.rs` (AES-256-GCM, keychain-held key, AAD = credential
   id). The push reuses the loadout push task pattern (`loadout/push.rs`: link-up push, push on
   change, hash skip, backoff). No new infrastructure.
3. **OpenCode does the sign-in flows; FTLL keeps the result.** OAuth and device flows already work
   through OpenCode's `/api/integration/{id}/connect/*` (U2). After a sign-in completes on any
   machine, that satellite reads the new credential (`GET /api/credential` carries `value`),
   uploads it to the construct sealed over the link, and deletes its local unmanaged copy. FTLL
   never reimplements a provider's OAuth.
4. **Materialise through OpenCode's credential API, not files or env.** A satellite applies each
   account with `POST /api/credential {id, integrationID, label, value, activate}` using a stable
   id `ftll-<vault id>`, updates in place, and activates the chosen one. No OpenCode restart, no
   `auth.json` writes, no `*_API_KEY` env. Custom OpenAI-compatible endpoints also write a
   `provider.<id>` block (name, `baseURL`, models) into FTLL's `opencode.json`, with the key as a
   credential.
5. **FTLL-managed credentials are marked and fenced.** A satellite only creates, updates, activates
   or deletes credentials whose id starts with `ftll-`. Anything else in that machine's OpenCode
   store is "local" and left alone, but listed so the user can import it (§4.3).
6. **Refresh converges by write-back with compare-and-swap.** Each machine's OpenCode refreshes an
   OAuth token when it needs to. The satellite notices (it compares the credential's value with
   what it last applied, on a short poll and after every run) and sends
   `credential.rotated {id, base_version, value}`. The construct accepts it only if `base_version`
   is current, bumps the version and pushes the new token set to every other machine within
   seconds. A loser of a simultaneous refresh gets the winner's set pushed and recovers. If every
   copy fails to refresh, the account becomes `needs_sign_in` and raises the Inbox item.
7. **Values never sit in plaintext anywhere durable except OpenCode's own store.** Commands and
   messages carrying a value are `Delivery::Now` only, never queued in the construct's `outbox`
   table, never in events, receipts, logs or `Debug` output (names, ids and byte counts only).
   Setting or reading credentials needs the `admin` scope. Apps never receive a value back.
8. **Scope.** An account goes to every machine by default. It can be limited to a set of machines
   (for a work key that must stay on a work box). Projects choose among accounts; they don't hold
   them.
9. **Revocation wipes.** Removing an account or narrowing its scope pushes a removal. A satellite
   whose device is revoked, or that is told by the construct it's unpaired, deletes every `ftll-*`
   credential from its OpenCode before it does anything else. Provider-side revocation is out of
   reach; the UI says "revoke the key at the provider too" for keys.

## 3. Model and protocol (`ftll-protocol/src/credential.rs`, new; PROTOCOL_VERSION main + 1)

`Account { id, integration, method, label, kind: Key | OAuth | Endpoint, scope: All | Machines(Vec),
state: Ok | Expiring | NeedsSignIn | Rejected, version, updated_at, last_used_at, machines:
Vec<(MachineId, Applied | Pending | Failed(reason))> }`. No value field, ever.

App to construct (admin):
- `account.list` → accounts and their per-machine state.
- `account.add_key { integration, label, key }` and `account.add_endpoint { name, base_url, key,
  models }`. Value-carrying, `Now` only. Validates by asking one online satellite to list models
  with it before saving; refused with a reason if the provider rejects it.
- `account.sign_in { integration, method, machine?, answers }` → drives U2's existing sign-in on a
  machine (default: the app's own machine's satellite, else any online one), then captures. Method
  questions (Copilot's `deploymentType`) are answered in the app, so every OAuth and device method
  becomes startable.
- `account.activate { id, scope: Everywhere | Machine | Project }`, `account.rename`,
  `account.set_machines`, `account.remove`.
- `account.import { machine }` → captures that machine's local (non-`ftll-`) credentials into the
  vault, one per account, after the user picks which.

Construct to satellite: `credentials.apply { rev, hash, accounts: [{ id, integration, label,
value (sealed for the link), version, active }], endpoints }` and `credentials.forget_all`.
Satellite to construct: `credential.captured`, `credential.rotated`, `credential.applied { hash,
results }`. All of these ride the existing construct-satellite link only.

## 4. Pieces

### 4.1 Construct
- `native/crates/ftll-commander/src/credentials/` (new): vault store (migration subject `credentials`,
  step 1), seal via `loadout/seal.rs`, CAS on `version`, the push task per satellite link, the
  rotation acceptor, state machine (Ok, Expiring, NeedsSignIn, Rejected), Inbox alert through H4's
  queue (or H1's inbox event if H4 isn't on main yet: one function to point).
- Settings chain: `account.active` per integration in U2's typed schema (everywhere, machine,
  project). Per-project choice reaches the satellite with `thread.create` like `providers.disabled`.

### 4.2 Satellite
- `native/crates/ftll-satellite/src/credentials.rs` (new): apply (create, update, activate, delete `ftll-*`
  only), capture after sign-in, rotation watcher (poll `GET /api/credential` every 30 s while any
  OAuth account exists, and after each run; compare to last applied; never log values), forget-all
  on revoke, report `credential.applied`.
- The external OpenCode server (U2) gets the same apply path.
- OpenCode 2.4.6 stores credentials in the session database. The separate server that
  ignores project config (including for multi-repository threads) gets the active
  FTLL-managed API key for each provider at startup and after account changes. Local
  logins and OAuth refresh tokens stay on the primary server. Use a managed API key
  or a custom endpoint for these isolated threads.
- `doctor` reports accounts by name and state, never values.

### 4.3 OpenCode adapter (`native/crates/ftll-opencode`)
- Typed client calls for `credential.create/update/delete/activate/list` and `connect/key`, with the
  value type `Credential.Value` (`OAuth {methodID, refresh, access, expires}`, `Key {key}`,
  `External {methodID}`) kept in a zeroising wrapper with a redacting `Debug`.
- Custom endpoint: `provider.<id>` config block written into FTLL's `opencode.json`.

### 4.4 App (`native/crates/ftll-ui`)
- Settings, **Accounts** page (replaces the "run `opencode auth login` on the machine" hints):
  providers with their accounts, active marker, per-machine state dots, Add account (sign in, paste
  a key, custom endpoint), Import from a machine, Rename, Make active, Limit to machines, Remove.
  The key field is a secure text field: never echoed back, cleared on submit.
- Onboarding: a "Connect an account" step after the machine is up, in the current design, skippable,
  reusing the Accounts sheet. Onboarding must stay beautiful (deslop review).
- The composer's model picker shows the account when a provider has more than one.
- Inbox: "Sign in to Anthropic again" with the account label, via H4's queue.

### 4.5 CLI (`native/apps/cli`)
- `ftll accounts list | add-key <integration> (key on stdin, never argv) | add-endpoint | sign-in
  <integration> | import --from <machine> | activate | remove`. Replaces the "Credentials stay in
  that machine's OpenCode" wording in `ftll providers`.

## 5. Proof (evidence for the PR)
- Simulation: extend the construct's deterministic simulation with the vault, two to three
  satellites, link drops, restarts, concurrent refreshes and revokes. Invariants: every online
  in-scope machine converges to the vault's latest version; a revoked or out-of-scope machine holds
  no `ftll-*` credential after its next contact; a value never appears in any event, receipt,
  outbox row or log line (scan them); at most one active account per integration per scope. 50k
  seeds once at the end.
- Race test: two satellites rotate the same OAuth credential at once; both end on the same newest
  token set.
- Crash test: kill the satellite between capture upload and local delete; no duplicate account and
  no lost login.
- Runtime tests and snapshots (dark, light): Accounts page with several accounts and states, add key,
  sign-in in progress, needs-sign-in, onboarding step.
- Real e2e: a custom OpenAI-compatible endpoint account added once on the construct, then a thread
  on a second satellite (fleet test) answers through it with a small model. The coordinator supplies
  the endpoint, key and model in a file (the user's gateway; a test convenience only, never shipped
  or mentioned in product copy). A real OAuth sign-in captured and pushed to a second machine is
  owed if it needs a person at the browser; say so.
- PARITY: the "Providers, models, accounts" rows marked with evidence; COMMANDER §2.6 rewritten.

## 6. Not in this unit
- Exporting the vault's seal key or a passphrase backup (P3, export and import): built there; the key
  travels sealed under the export's passphrase (`docs/COMMANDER.md` §7.2, P3).
- Account choice stays manual. At a limit, choose another account or wait for the reset.
- The construct stores agent secrets and provider keys in [FTLL Vault](SECRETS.md).
- [Per-thread login](PER-THREAD-LOGIN.md) describes the planned manual override and its tests.

## 7. As built (unit K1)

Code: `ftll-protocol/src/credential.rs`; `ftll-commander/src/credentials/` (`store` is the
`credentials` subject, step 1; `vault` the changes, each synchronous on the core; `push` the task per
link); `ftll-satellite/src/credentials.rs`; `ftll-opencode/src/credentials.rs`; `ftll-backend`'s
`CredentialOp` behind `Capabilities::credentials`; `ftll-ui/src/settings/accounts*.rs` (the
settings page `Page::Accounts`, also in search and the palette) and the onboarding step
(`setup::Step::Accounts`, resumable like the others); `native/apps/cli/src/accounts.rs`.

**Measured on OpenCode 2.4.6** (an isolated `opencode serve`): `POST /api/credential` refuses an id
it has (409) and `PATCH` changes only the label, so a value can't be replaced in place. The first
credential of a provider becomes active whatever `activate` says; deleting the active one makes
another active; `DELETE` and `activate` answer 204 for an id that isn't there. A `providers.<id>`
block written to the watched config file (`package: @ai-sdk/openai-compatible`,
`settings.baseURL`, `models`) is live at once, and a credential with that `integrationID` is sent
to it as `Bearer`. Anthropic offers only a key in 2.4.6 (no Claude Pro/Max sign-in; `claude-agent`
reads Claude Code's own login on each machine as an `external` credential). A real OAuth refresh
wasn't observed: no subscription was signed in on the test machine.

**Decisions the plan didn't make** (each reversible):

1. A machine's copy is `ftll-<account>.<version>`. A new value goes in under a new id and the old
   one is removed after, so a provider is never without a login. The satellite keeps a copy whose
   value matches, and treats a copy newer than the push (refreshed there) as a refresh to send up.
2. A value travels as OpenCode's whole `Credential.Value` JSON, so OAuth metadata survives. "Sealed
   for the link" is the link's own encryption: values are sealed at rest (AES-256-GCM under the
   loadouts' keychain key, bound to `credential:<id>`), and on the wire only inside a push or an
   uplink on the satellite's own link.
3. `external` credentials (another tool's login, a cloud profile) are never captured: they point at
   something on that machine. `account.local` lists them as not importable.
4. The active account is chosen everywhere or per machine, in the vault's own table with the
   settings chain's precedence (machine, then everywhere, then the oldest). Per project isn't
   built: OpenCode 2.4.6 keeps one active credential per provider for the whole server and has no
   per-session choice, so two threads of different projects on one machine couldn't differ.
5. Accounts write no events to the construct's log (rows and receipts only), so no value can reach
   the log or its mirrors by construction.
6. A key is checked by one online machine listing models with it (Anthropic, OpenAI, OpenRouter,
   Groq, Mistral, DeepSeek, xAI, Fireworks, Together, and custom endpoints). Only a 401 or 403
   refuses it; no machine online, or an unchecked provider, saves it unchecked. An endpoint added
   without models gets the list the endpoint answers.
7. An endpoint's provider id is made from its name (`provider_id`), refused when OpenCode already
   has a provider of that id that FTLL didn't add.
8. Refreshes are noticed every 30 s and after each push, not after each run. A login is broken when
   OpenCode's integration status says so; the account needs signing in again once every machine
   holding its current version says so.
9. The Inbox: H4's decision queue reads `ftll_commander::credentials::alerts` in its alerts block
   (key `alert:account:<id>:<version>`, "Sign in to OpenAI again"), so the account waits in the
   Inbox and counts toward what waits on the user until it is dismissed or signed in again; every
   account change wakes the queue. The Accounts page shows the same state with Sign in again.
10. Revocation: a satellite refused for its credential (`RefusalCode::Auth`, which is what a
    revoked device gets when it redials) forgets every `ftll-` credential and endpoint first.
    `credentials.forget_all` is there for the construct to send.
11. `ftll doctor` lists the construct's accounts by name and state (a login that needs a person
    is a note, not a failure). A run that fails on its provider's FTLL account, when OpenCode says
    that login is broken or the error reads as a refused login or key, shows the account's words
    ("Sign in to OpenAI again", "OpenAI refused the key Work") in its error item and outcome
    instead of the provider's raw error. Each run's end marks the account its provider uses there
    (the thread's model, else the project's `models.text`), and the next scan reports those uses
    (`credential.used`, protocol 46); the construct moves `last_used_at` forward only, for
    accounts in that machine's scope. (S5, 2026-12-11.)
12. Owed: a real OAuth sign-in captured on one machine and used on another needs a person at a
    browser.

**Evidence.** `native/crates/ftll-commander/tests/it/tools/accounts.rs` (a key reaching two machines,
activation, limits, removal, a sign-in handed up, a refused key, nothing queued, and no value in any
file, log line or reply; the refresh race; a crash before release; a revoked satellite).
`credentials_simulation.rs` (the vault and three satellites, link losses, restarts, concurrent
refreshes, broken logins, revokes; invariants above plus token lineage). `auth/tests.rs` (a `read`
device lists but can't add or remove). `native/apps/cli/tests/it/e2e_two_satellites/accounts.rs` (a real
fleet: an endpoint added once with `ftll accounts add-endpoint`, a thread on the second satellite
answering through it).

## Per-login usage

Settings and onboarding read `account.usage` independently of `account.list`. The construct
asks one online machine that has each account version. A machine checks its installed copy
without activating it. Only the account ID, version, window, usage or spend, limit status and
reset time come back. Replacing a login discards its old readings.

- OpenCode Go reports workspace limits. FTLL checks the active login and workspace ID before
  using OpenCode's local report. For another login on the public OpenCode Console, FTLL asks
  its Go and budget endpoints directly. A custom Console can only report the active workspace.
- ChatGPT and Claude subscriptions can report rolling and weekly limits. OpenRouter keys
  can report spending, with or without a cap.
- API keys and custom endpoints can report request and token rate limits in the headers
  of their model list response. These windows describe request rates, separate from a
  subscription allowance. Checking usage never starts a generation.

The app shows the fullest window, with exhausted windows first. As in the composer, a window
is near its limit from 75 percent. If a provider gives no usable numbers, the row says
**Usage not reported**. A project’s token count cannot identify which login paid for a run.
