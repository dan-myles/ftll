# Accounts

Add a provider in Settings › Accounts. Choose an API key or the provider's
sign-in flow. A thread uses the machine default unless you pin a login.
A missing pin stops the request. See [per-thread login](PER-THREAD-LOGIN.md).

The Construct stores account material separately from ordinary settings.
Refresh and capture must match the authenticated machine, version, scope
and pending sign-in. A lost pending sign-in after restart requires a new
attempt. A stale reply cannot replace a newer account.

After changing machines, verify the selected account and model. Usage
readings, including empty results, can be cached for 30 seconds per applied
version. Never paste API credentials into a thread or ordinary setting.
