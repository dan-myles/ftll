/*
 * Times as the grid prints them, fixed to one shape each so the columns
 * line up: `14:02` today, `Mon` this week, `3 Oct` this year, `Oct 24`
 * another year.
 */
const clock = new Intl.DateTimeFormat("en-GB", {
  hour: "2-digit",
  minute: "2-digit",
  hour12: false,
})
const weekday = new Intl.DateTimeFormat("en-GB", { weekday: "short" })
const date = new Intl.DateTimeFormat("en-GB", {
  day: "numeric",
  month: "short",
})
const year = new Intl.DateTimeFormat("en-GB", {
  month: "short",
  year: "2-digit",
})

const day = 86_400_000

/** Midnight at the start of today. */
function midnight(now: Date) {
  return new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
}

/** The time of day, `HH:MM`. */
export function hour(iso: string) {
  return clock.format(new Date(iso))
}

/** When a thread last moved, in the inbox's six-cell time column. */
export function when(iso: string) {
  const at = new Date(iso)
  const now = new Date()
  const today = midnight(now)

  if (at.getTime() >= today) {
    return clock.format(at)
  }
  if (at.getTime() >= today - 6 * day) {
    return weekday.format(at)
  }
  if (at.getFullYear() === now.getFullYear()) {
    return date.format(at)
  }
  return year.format(at)
}

/** When a message arrived, for a folded message: the day as the list says it, then the time. */
export function short(iso: string) {
  const at = new Date(iso)
  if (at.getTime() >= midnight(new Date())) {
    return clock.format(at)
  }
  return `${when(iso)} ${clock.format(at)}`
}

/** When a message was sent, in full: `Tue 14 Oct 2026 · 14:02`. */
export function stamp(iso: string) {
  const at = new Date(iso)
  return `${weekday.format(at)} ${date.format(at)} ${at.getFullYear()} · ${clock.format(at)}`
}

/** The group a thread belongs to in the inbox: today, yesterday, last week, or older. */
export function bucket(iso: string) {
  const at = new Date(iso).getTime()
  const today = midnight(new Date())

  if (at >= today) {
    return "today"
  }
  if (at >= today - day) {
    return "yesterday"
  }
  if (at >= today - 7 * day) {
    return "last week"
  }
  return "older"
}
