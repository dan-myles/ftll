# Secrets

Add a value in Settings › Secrets or use `ftll secret set NAME`. The Construct
owns the vault. Keep values out of prompts, transcripts, receipts, diagnostics
and retry queues. Resolve references only at the point of use. The live MCP
catalog also holds bearer URLs. Protect its database as a credential.

The vault uses libsodium XChaCha20-Poly1305. The local key file lets a
headless Construct start without an interactive Keychain prompt. Anyone with
both the key and database can read the vault. Isolate the service account,
protect backups and transfer the key separately. Keychain can still prompt
when FTLL imports a legacy secret. Mac pairings use private files (0600
under a 0700 `keychain/` folder). [Import older pairings before upgrading](UPGRADE.md#before-updating-a-paired-mac).
Linux device tokens can fall back to files if the session secret service
is unavailable. Strict secret operations must fail closed.

## The operator vault (`ftll-secret-helper/1`)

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

## Agent access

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
can still write a file, send data elsewhere or print a different encoding.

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

Use a temporary home and `FTLL_KEYCHAIN=file` for tests. The [vault package](../blood/secrets/README.md)
documents ownership checks, provider errors and the library build.
