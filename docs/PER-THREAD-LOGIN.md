# Per-thread login (b54R)

A thread follows the machine default until the user pins a login.
Threads can use different logins for one provider at once. At a limit, the user switches
or waits. A missing or expired login blocks that pin.

## Why a local relay

OpenCode 2.4.6 activates credentials for an entire integration. Switching the active
credential before each prompt races other threads, background work and retries.
Running a separate server per account also splits session recovery across databases.
In a local Apple silicon measurement each extra server used about 293 MiB at idle.

The Blood satellite runs one loopback listener for the managed OpenCode server
and its restricted companion. Both see a private provider alias per account.
Only the satellite maps that alias and its versioned model ID back to a fixed
upstream. It does this in memory, so a second service, a shared proxy password
and a downloaded executable are unnecessary.

## Which logins the relay accepts

An unpinned built-in provider uses OpenCode’s normal credential and model catalog.
It can use the Responses API and models outside the table. The table limits only
which built-in models offer a pin.

The relay accepts Vault endpoints that speak OpenAI Chat Completions over HTTPS or
loopback HTTP. A pinned built-in key uses a fixed destination. An account
snapshot cannot give a custom endpoint the ID of a native login.

| API key | Chat models |
| --- | --- |
| OpenAI | gpt-4.1, gpt-4.1-mini, gpt-4.1-nano, gpt-4o, gpt-4o-mini |
| Groq | llama-3.1-8b-instant, llama-3.3-70b-versatile |
| DeepSeek | deepseek-chat, deepseek-reasoner |

Other providers and OAuth logins have no pin route. OpenCode still refreshes OAuth
for the machine default. The restricted server copies active native API keys and
short-lived alias keys and removes them on revocation. It never gets OAuth refresh tokens.

## Choosing a login

Choose an account next to the model in an idle thread. The checkmark marks the
thread's choice. **Machine default** follows changes in Accounts. Selecting a
named login pins it, even if that account is the default today. During a run
the composer shows the login recorded when the run started. Settings →
Subscriptions lists subscription logins, which still follow the machine default.

From the terminal, run `ftll accounts thread THREAD` to see
the current choice and the Vault logins available for the thread's model. Append
an account ID to pin that version or `default` to follow the machine again.
Pinning requires a managed OpenCode server and an available relay route.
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

## Request path and recovery

1. The Construct sends the accounts in scope for this satellite. The satellite
   hashes the account ID for the alias and the account version plus public model
   ID for its private model. Replacing a key invalidates previous model IDs.
   The alias config contains a loopback URL and model names. OpenCode receives
   a separate random bearer for each alias through its credential API.
2. The picker reads the persisted selection and its revision. Changing a login
   requires an idle thread with no queued sends or pending approvals. The user
   can still see a saved selection after the corresponding login disappears.
3. At admission, match the provider, model, account and version. Record the pin
   with the run, queue entry and outbox message. Before sending, verify the
   session model through OpenCode. A steer or replay must already have the
   right model. If the route is unavailable, leave the conversation readable
   and stop the send. Returning to the machine default is an explicit choice.
4. The relay accepts only a POST to `/v1/chat/completions`. Check the bearer
   and private model together. Replace the model with its public name and
   send one request to the configured upstream. OpenSSL verifies the system
   trust chain and hostname for HTTPS. Never follow redirects, retry a POST,
   or fall back to another account. Up to 256 relay streams can run at once.
   Excess requests receive HTTP 429 with a retry message.
5. Discard upstream errors and headers. Check complete response lines for an
   echoed key before forwarding them, including across network chunk boundaries.
   A 401 or 403 blocks the account version. Removing the route stops further
   forwarding. New satellite processes issue new loopback credentials.
6. Keep the public model in the transcript and on the wire. Moves, retries and
   background actions that cannot confirm the saved pin must fail closed.

The previous Rust release used CLIProxyAPI between two loopback listeners.
Blood packages need neither that executable nor its license command.
