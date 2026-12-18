# Per-thread login (b54R)

A thread follows the machine default until the user pins a login.
Threads can use different logins for one provider at once. At a limit, the user switches
or waits. A missing or expired login blocks that pin.

## Why a local proxy

In [OpenCode 2.4.6](../native/crates/ftll-opencode/openapi/opencode-2.4.6.json),
`credential.activate` changes the active credential of an entire integration. Neither
`Model.Ref` nor `session.prompt` takes a credential ID. Serial switches race background
requests. An extra OpenCode per login cost 293 MiB median idle RSS on Apple silicon before
MCP or language servers, and would split recovery across databases.

Keep the existing OpenCode server, its DB and its restricted companion for projects that
disallow plugins. Both use one supervised [CLIProxyAPI v8.1.31](https://github.com/router-for-me/CLIProxyAPI/tree/v8.1.31)
per machine.

## What worked

A disposable Apple silicon run used two OpenCode providers on one 2.4.6 server. Each mapped
`chat` to a different `modelID` (`ftll-a/chat` and `ftll-b/chat`). Each CLIProxy group had
one prefix, one upstream and one disposable key. A loopback relay checked the key and model
before forwarding to the test gateway. Two concurrent generations answered “pong” in 688 and
862 ms. The relay saw each prompt once on its intended route. Both used the same hosted
gateway login. Billing across real subscriptions remains untested.

With a fake upstream, `session.generate` (the title API) used the parent's route for both
parent and child. We checked the upstream request because the child's creation reply alone
did not establish the route. A forced 401 reached one route once. Unprefixed and unknown
models reached neither.

In three fresh local runs both routes appeared after 77, 155 and 185 ms. CLIProxy peaked at
76.2 to 78.9 MiB RSS (`wait4`, macOS arm64). These short runs exclude the cost of the FTLL
relay, real OAuth clients and a full loadout.

## Which logins the relay accepts

The relay accepts Vault endpoints that speak OpenAI Chat Completions over HTTPS or
loopback HTTP. A built-in key uses a fixed destination. A custom endpoint with the
same provider ID blocks the built-in route.

| API key | Chat models |
| --- | --- |
| OpenAI | gpt-4.1, gpt-4.1-mini, gpt-4.1-nano, gpt-4o, gpt-4o-mini |
| Groq | llama-3.1-8b-instant, llama-3.3-70b-versatile |
| DeepSeek | deepseek-chat, deepseek-reasoner |

Other providers and OAuth logins have no pin route. OpenCode still refreshes OAuth
for the machine default. The restricted server copies the short-lived alias keys and
removes them on revocation. It never gets OAuth refresh tokens.

`scripts/e2e/cliproxy.sh` uses a local upstream. The checks cover request routing and
credential isolation. They do not check hosted model availability or billing.

## Choosing a login

Choose an account next to the model in an idle thread. The checkmark marks the
thread's choice. **Machine default** follows changes in Accounts. Selecting a
named login pins it, even if that account is the default today. During a run
the composer shows the login recorded when the run started. Settings →
Subscriptions lists subscription logins, which still follow the machine default.

From the terminal, run `ftll accounts thread THREAD` to see
the current choice and the Vault logins available for the thread's model. Append
an account ID to pin that version or `default` to follow the machine again.
Pinning requires a managed OpenCode server and a build with the bundled proxy.
Leave the Settings text model empty. An explicit text model would send titles and
summaries through the machine login. OpenCode agent and command model overrides
also block pinned requests.

Each pin names one version of the login. After a key replacement, choose the
login again. Pending messages keep their original login. If it is gone, discard
those messages before changing the pin and send them again. A restart reuses
the original message ID only when OpenCode confirms the expected session model.

An outside device with operate access can use `ftll_thread` to call `login_set`
with the revision from `logins` and a selection of `"default"` or
`{"pin":{"account":"acc_example","version":7}}`. In-thread agents cannot switch
logins. A stale revision or account version requires a fresh choice. Finish any
running work, answer pending requests and clear the queue before switching.

## Release and license

CLIProxyAPI v8.1.31 ships under the [MIT license](https://github.com/router-for-me/CLIProxyAPI/blob/v8.1.31/LICENSE).
The license permits redistribution with its copyright and permission notice. We compared the
license in the release archive with the one in the tagged source and kept the [notice](../native/crates/ftll-satellite/src/credentials/proxy/CLIProxyAPI-LICENSE.txt)
verbatim. The macOS bundle puts it in `Contents/Resources`. Run `ftll --cliproxy-license`
to verify the embedded executable and print the same notice on a headless install.

The [bundle script](../scripts/bundle-macos.sh) embeds the executable in `ftll` so the app,
standalone CLI, SSH installs and binary updates carry the same version. It checks the archive
SHA-256 before extraction and the executable SHA-256 after signing. The satellite checks it
again when staging its private copy. For an offline bundle, point `FTLL_CLIPROXY_ARCHIVE` at
the release tarball. Ordinary Cargo builds skip the download. To build with a local copy, set
`FTLL_BUNDLE_CLIPROXY` to the pinned executable at build time.

## Request path and recovery

1. The Construct sends only in-scope [Vault](BYOK.md) accounts. The satellite builds a
   private provider alias from the stable account ID. Map each alias to a unique model
   prefix with one credential. Reject duplicate routes, provider or model mismatches
   and collisions with user providers. Hide internal aliases from catalogs, defaults,
   imports and user input. A client names an account, never a proxy route.
2. Start the proxy on first use under a watchdog with a clean environment and private
   working directory. Bind loopback only. Disable management, discovery, plugins, remote
   catalogs, request logging (including error files), failover and retries. Authenticate
   each launch, check its exact model list and reject unauthenticated access before use.
   Share concurrent starts. Reap verified survivors, back off on crashes and stop with
   the satellite. A failed proxy blocks pins only. Ship a checksummed binary with its
   MIT license. Never discover a proxy on PATH or load user config.
3. Keep upstream secrets out of arguments, environment, generated configs, events and logs.
   CLIProxy client keys open the whole proxy. Only the satellite and proxy hold that key.
   Give OpenCode one short-lived loopback credential per alias through its credential API.
   Check the token, alias and model together on ingress. On egress check a separate route
   token, version and scope, then attach the Vault credential to a fixed upstream with
   redirects off. Rotate tokens on restart. Use 0700 directories and 0600 files. Same-user
   hostile code remains outside this boundary.
4. Pin under the thread lock, only while idle with no queued sends, children or approvals.
   Check the account, version, provider, scope and model at admission and again before
   dispatch. Save the effective account ID and version with each accepted message and run.
   Use them for usage, errors, retries and steers. Switch the session model to the alias and read it
   back before sending. Titles, compaction, drafts, agents and forks inherit the route.
   Reject overrides that escape it, including a different Settings text model. A machine
   move must reauthorize the same account before import.
5. Revoke routes before acknowledging removal. Reject stale requests, cancel affected
   work, wipe local copies and finish interrupted cleanup at boot. One refresh owner per
   OAuth login writes back through Vault's version check. Reject unsupported flows until
   their adapter proves refresh, revoke and account isolation. External servers and
   machine-local logins cannot be pinned.
6. On restart or reconnect, reconcile Vault versions, proxy health and OpenCode aliases
   before resuming. Use the existing session spine and checkpoints. Compare the durable
   pin to the server's model before replaying the original message ID. If uncertain,
   keep the transcript readable and ask the user to sign in again or change the pin.

## Delivery order

Keep pinning unavailable until the backend can enforce it. Six backend commits, then two
for the controls and rehearsal.

1. Compile one route per account and model. Test duplicate routes, crossed credentials,
   unknown aliases, rejection and absence of upstream secrets with two concurrent routes.
2. Supervise the pinned proxy binary. Test a first-use race, a port collision, a wrong
   binary, death on either side of readiness and satellite death.
3. Wire the authenticated relay, Vault apply and revocation. Race rotation with removal,
   crash around publication and cleanup, and scan files and logs for canaries.
4. Add and verify provider-specific adapters. Test OAuth expiry, refresh conflicts,
   restricted projects and unsupported logins. Block any unverified adapter.
5. Add the capability, revision-checked pin command, CLI, MCP, protocol bump and next
   satellite migration. Old rows follow the default. Race selection, send and a move.
6. Route all generation and recovery. Crash before and after the switch, send and
   checkpoint. Simulate duplicate commands, gaps and reconnects. Assert one account per
   accepted message, no duplicate turn and no use after revocation.
7. Add the manual picker, Subscriptions and the effective account on running threads.
   Test with Runtime, both themes and Reduce Motion.
8. Rehearse two concurrent pins on a disposable fleet, including a real child, title,
   default switch, rejection, restart, revocation and recovery. Check upstream receipts.
