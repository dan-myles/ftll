const day = new Intl.DateTimeFormat("en-US", {
  day: "numeric",
  month: "short",
  year: "numeric",
})

/**
 * An amount in the currency's minor unit, such as cents, as a price tag. Whole
 * amounts drop their zero decimals: `40000` USD is `$400`, `39999` is `$399.99`.
 */
export const money = (amount: number, currency: string) => {
  const digits =
    new Intl.NumberFormat("en-US", {
      currency,
      style: "currency",
    }).resolvedOptions().maximumFractionDigits ?? 2
  const value = amount / 10 ** digits

  return new Intl.NumberFormat("en-US", {
    currency,
    minimumFractionDigits: Number.isInteger(value) ? 0 : digits,
    style: "currency",
  }).format(value)
}

/** An ISO timestamp as an English short date in the runtime's time zone. */
export const date = (iso: string) => day.format(new Date(iso))
