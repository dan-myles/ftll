import { randomUUID } from "expo-crypto"
import * as SecureStore from "expo-secure-store"
import { AppState } from "react-native"
import { z } from "zod"

/*
 * Who is using the app, signed in or not: the ids every span, log, and
 * request carries so one visit can be followed from the app through Argo.
 *
 * This is Argo's visitor contract (`services/argo/src/shared/visitor.rs`),
 * kept on the device instead of in cookies. The install's anonymous id lasts
 * until the app is removed and becomes `enduser.pseudo.id`; a visit becomes
 * `session.id`, and ends after thirty minutes without a request or a day in
 * all, when the next request starts a new one and names the old one as
 * `session.previous_id`. Argo reads them from the `baggage` every request
 * sends, since the app gets no cookies.
 */

const ANONYMOUS = "visitor.anonymous"
const SESSION = "visitor.session"
const IDLE = 30 * 60 * 1000
const LIFETIME = 24 * 60 * 60 * 1000

const Visit = z.object({
  id: z.uuid(),
  seen: z.number(),
  started: z.number(),
})
type Visit = z.infer<typeof Visit>

/** The install's id, made on first launch. */
function install() {
  const stored = SecureStore.getItem(ANONYMOUS)
  if (z.uuid().safeParse(stored).success && stored) {
    return stored
  }
  const id = randomUUID()
  SecureStore.setItem(ANONYMOUS, id)
  return id
}

/** `enduser.pseudo.id`: the install, across visits and sign-ins. */
export const anonymous = install()

const stored = SecureStore.getItem(SESSION)
let visit: Visit | undefined = Visit.safeParse(
  stored ? JSON.parse(stored) : undefined,
).data
let previous: string | undefined

function save() {
  SecureStore.setItem(SESSION, JSON.stringify(visit))
}

/**
 * This visit, `session.id`, starting a new one when the last has ended, and
 * restarting the idle clock. Only the request that starts a visit names the
 * one it replaced, as Argo's cookies do.
 */
export function session() {
  const now = Date.now()
  if (!visit || now - visit.seen > IDLE || now - visit.started > LIFETIME) {
    previous = visit?.id
    visit = { id: randomUUID(), seen: now, started: now }
    save()
  }
  visit.seen = now

  const replaced = previous
  previous = undefined
  return { id: visit.id, previous: replaced }
}

/** The visit as W3C `baggage`, for requests to the application's own origin. */
export function baggage() {
  const { id, previous: replaced } = session()
  return [
    `enduser.pseudo.id=${anonymous}`,
    `session.id=${id}`,
    ...(replaced ? [`session.previous_id=${replaced}`] : []),
  ].join(",")
}

// Keep the idle clock across launches: a visit left in the background
// continues if the app returns within thirty minutes.
AppState.addEventListener("change", (state) => {
  if (state === "background" && visit) {
    save()
  }
})
