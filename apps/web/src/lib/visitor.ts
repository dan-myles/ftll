/*
 * Who is visiting, signed in or not: the ids every span, log, and error
 * carries so one visit can be followed across the browser, Web, and Argo.
 *
 * This is Argo's contract in `services/argo/src/shared/visitor.rs`, for the
 * page loads that reach Web first. `anonymous_id` names the browser for a
 * year and becomes `enduser.pseudo.id`; `session_id` names one visit as
 * `<id>.<started>` and becomes `session.id`. A visit ends after thirty
 * minutes without a request or a day in all. Only browsers get cookies:
 * their requests carry `Sec-Fetch-Site`.
 */

const ANONYMOUS = "anonymous_id"
const SESSION = "session_id"
const YEAR = 365 * 24 * 60 * 60
const IDLE = 30 * 60
const LIFETIME = 24 * 60 * 60
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/iu

/** The visitor behind a request, and the cookies that keep its ids. */
export interface Visitor {
  /** `enduser.pseudo.id`: the browser, across visits and sign-ins. */
  readonly anonymous: string
  /** `session.id`: this visit. */
  readonly session: string
  /** `session.previous_id`: the visit this request's visit replaced. */
  readonly previous?: string
  /** `Set-Cookie` values to send back. */
  readonly cookies: readonly string[]
}

/**
 * A browser's ids from its cookies, starting any that are missing or
 * expired. Undefined for requests that are not a browser's.
 */
export function visit(request: Request): Visitor | undefined {
  if (!request.headers.has("sec-fetch-site")) {
    return undefined
  }

  const jar = new Map(
    (request.headers.get("cookie") ?? "").split(";").flatMap((pair) => {
      const index = pair.indexOf("=")
      return index > 0
        ? [[pair.slice(0, index).trim(), pair.slice(index + 1).trim()] as const]
        : []
    }),
  )
  const secure = request.headers.get("x-forwarded-proto") === "https"
  const cookie = (name: string, value: string, age: number) =>
    `${name}=${encodeURIComponent(value)}; Path=/; Max-Age=${age}; HttpOnly${secure ? "; Secure" : ""}; SameSite=Lax`
  const cookies: string[] = []
  const seconds = Math.floor(Date.now() / 1000)

  // A browser keeps its anonymous id; a new one gets a cookie.
  let anonymous = decodeURIComponent(jar.get(ANONYMOUS) ?? "")
  if (!UUID.test(anonymous)) {
    anonymous = crypto.randomUUID()
    cookies.push(cookie(ANONYMOUS, anonymous, YEAR))
  }

  // A visit continues until its cap; its cookie's idle clock restarts on
  // every request.
  const [id = "", start = ""] = decodeURIComponent(
    jar.get(SESSION) ?? "",
  ).split(".")
  const started = Number(start)
  const current =
    UUID.test(id) && Number.isInteger(started) && seconds - started < LIFETIME
  const session = current ? id : crypto.randomUUID()
  const previous = !current && UUID.test(id) ? id : undefined
  cookies.push(
    cookie(SESSION, `${session}.${current ? started : seconds}`, IDLE),
  )

  return { anonymous, session, previous, cookies }
}
