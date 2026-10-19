# Shared utilities

Dependency-free formatters, imported from `@ftll/lib/format`.

- `money(amount, currency)` formats an amount in the currency's minor unit, as
  Polar sends it, so `39999` USD is `$399.99`. Whole amounts drop their zero
  decimals: `40000` USD is `$400`.
- `date(iso)` formats a date as an English short month, day, and year using the
  runtime's time zone.
