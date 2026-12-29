# Rented machines

Review the size, price, running limit, expiry and monthly spending cap
before confirming a rental. Keep the provider key in the Construct vault.
A reservation counts until the provider confirms the outcome.

## When a request times out

Refresh the existing request. Creating another one can incur another charge.
The Construct journals attempts and shares one reconciliation lease. It
polls active operations every two seconds and idle machines every thirty.
A missing entry on a list page proves nothing. Confirm absence with an
individual lookup.

A cancelled create with a lost reply still holds its reservation. After
the provider's 24-hour idempotency window, reconcile the machine manually
before retrying. Retry an interrupted pairing using the existing rental.
A failed drain removes only a cordon this operation owns. A later admin
change takes precedence. Check deletion even after a stop succeeds.

Provider calls require verified HTTPS, a 30-second deadline and responses
under 4 MiB. Provider output can contain secrets. Report the operation
and its status without copying the response into logs.
