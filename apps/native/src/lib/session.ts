import { createWorkOS, OauthException } from "@workos-inc/node/worker"
import * as Linking from "expo-linking"
import * as SecureStore from "expo-secure-store"
import * as WebBrowser from "expo-web-browser"
import { use, useSyncExternalStore } from "react"
import { z } from "zod"

import { ENV } from "#native/env.generated.ts"

/*
 * The WorkOS session, held on the device.
 *
 * The app is a public WorkOS client: it signs in through AuthKit in the
 * system browser with PKCE, holds no secret, and keeps the tokens WorkOS
 * returns in SecureStore. Argo verifies the access token on every request and
 * stores a user new to its stage on first use. Nothing refreshes on a timer:
 * `token` refreshes when a request needs a token that is about to expire, and
 * a refresh WorkOS refuses signs the device out. React reads the session as
 * an external store, so signing in or out re-renders whatever depends on it.
 */

const workos = createWorkOS({ clientId: ENV.WORKOS_NATIVE_CLIENT_ID })

/** Where AuthKit returns, under this variant's scheme, such as `ftll-dev://auth/callback`. */
export const redirectUri = Linking.createURL("auth/callback")
const signedOutUri = Linking.createURL("auth/signed-out")

const SESSION = "workos.session"
const PKCE = "workos.pkce"
/** A sign-in has ten minutes to come back, as on the web. */
const PKCE_TTL = 10 * 60 * 1000
/** Refresh a token this close to expiring rather than send it. */
const LEEWAY = 30 * 1000

const Session = z.object({
  accessToken: z.string().min(1),
  refreshToken: z.string().min(1),
  user: z.object({
    email: z.string(),
    firstName: z.string().nullable(),
    id: z.string(),
    lastName: z.string().nullable(),
  }),
})
export type Session = z.infer<typeof Session>

const Pkce = z.object({
  codeVerifier: z.string().min(1),
  expiresAt: z.number(),
  state: z.string().min(1),
})

/** The access token claims the app reads; WorkOS signs them, Argo verifies them. */
const Claims = z.object({ exp: z.number(), sid: z.string() })

/** What AuthKit sends back to `redirectUri`. */
export interface Callback {
  code?: string
  state?: string
  error?: string
  error_description?: string
}

let current: Session | null = null
const listeners = new Set<() => void>()

function publish(next: Session | null) {
  current = next
  for (const listener of listeners) {
    listener()
  }
}

/** The stored value, or null when it is missing or no longer parses. */
async function read<T>(key: string, schema: z.ZodType<T>) {
  const stored = await SecureStore.getItemAsync(key)
  const parsed = schema.safeParse(stored ? JSON.parse(stored) : null)
  return parsed.success ? parsed.data : null
}

async function restore() {
  publish(await read(SESSION, Session))
}

const restored = restore()

/** The token's claims, unverified: the app only reads its own token's expiry and session. */
function claims(jwt: string) {
  const payload = (jwt.split(".")[1] ?? "")
    .replaceAll("-", "+")
    .replaceAll("_", "/")
  const padded = payload.padEnd(Math.ceil(payload.length / 4) * 4, "=")
  return Claims.parse(JSON.parse(atob(padded)))
}

/** Keep what WorkOS returned, with only the user fields the app shows. */
async function save({ accessToken, refreshToken, user }: Session) {
  const session: Session = {
    accessToken,
    refreshToken,
    user: {
      email: user.email,
      firstName: user.firstName,
      id: user.id,
      lastName: user.lastName,
    },
  }
  await SecureStore.setItemAsync(SESSION, JSON.stringify(session))
  publish(session)
  return session
}

async function clear() {
  await Promise.all([
    SecureStore.deleteItemAsync(SESSION),
    SecureStore.deleteItemAsync(PKCE),
  ])
  publish(null)
}

let refreshing: Promise<string | null> | undefined

/** Trade the refresh token once, however many requests are waiting on it. */
function refresh(session: Session) {
  refreshing ??= renew(session)
  return refreshing
}

async function renew({ refreshToken }: Session) {
  try {
    const authentication =
      await workos.userManagement.authenticateWithRefreshToken({ refreshToken })
    const session = await save(authentication)
    return session.accessToken
  } catch (error) {
    // WorkOS ended the session; anything else, such as being offline, fails
    // this request and leaves the session for the next one.
    if (error instanceof OauthException && error.error === "invalid_grant") {
      await clear()
      return null
    }
    throw error
  } finally {
    refreshing = undefined
  }
}

/**
 * The access token for the next request, refreshed when it is about to
 * expire, or null when nobody is signed in.
 */
export async function token() {
  await restored
  if (!current) {
    return null
  }

  if (claims(current.accessToken).exp * 1000 > Date.now() + LEEWAY) {
    return current.accessToken
  }
  return refresh(current)
}

/**
 * Sign in through AuthKit in the system browser.
 *
 * @remarks
 * The verifier and state wait in SecureStore, so a callback still completes
 * when Android restarts the app to deliver it through `auth/callback`.
 * Dismissing the browser signs nobody in and is not an error.
 */
export async function signIn() {
  const { url, state, codeVerifier } =
    await workos.userManagement.getAuthorizationUrlWithPKCE({
      provider: "authkit",
      redirectUri,
      screenHint: "sign-in",
    })
  await SecureStore.setItemAsync(
    PKCE,
    JSON.stringify({ codeVerifier, expiresAt: Date.now() + PKCE_TTL, state }),
  )

  const result = await WebBrowser.openAuthSessionAsync(url, redirectUri)
  if (result.type !== "success") {
    return
  }
  const { searchParams } = new URL(result.url)
  await complete(Object.fromEntries(searchParams))
}

const completions = new Map<string, Promise<void>>()

/**
 * Exchange AuthKit's code for a session, once per callback.
 *
 * @remarks
 * On Android both the browser session and the `auth/callback` route may
 * receive the same callback, so each is exchanged once and both await it; a
 * failed one keeps failing the same way rather than retrying a spent code. A
 * state that does not match the stored one never reaches WorkOS.
 */
export function complete(params: Callback) {
  const key = params.code ?? params.error ?? ""
  const pending = completions.get(key) ?? exchange(params)
  completions.set(key, pending)
  return pending
}

async function exchange({
  code,
  state,
  error,
  error_description: description,
}: Callback) {
  if (error) {
    throw new Error(description ?? error)
  }
  if (!code) {
    throw new Error("WorkOS returned no authorization code.")
  }

  const pkce = await read(PKCE, Pkce)
  if (!pkce || pkce.state !== state || pkce.expiresAt < Date.now()) {
    throw new Error("This sign-in expired or began elsewhere. Try again.")
  }
  await SecureStore.deleteItemAsync(PKCE)

  const authentication =
    await workos.userManagement.authenticateWithCodeAndVerifier({
      code,
      codeVerifier: pkce.codeVerifier,
    })
  await save(authentication)
}

/**
 * Forget the session on the device, then end it at WorkOS, which returns to
 * `auth/signed-out`.
 */
export async function signOut() {
  const session = current
  await clear()
  if (!session) {
    return
  }

  const url = workos.userManagement.getLogoutUrl({
    returnTo: signedOutUri,
    sessionId: claims(session.accessToken).sid,
  })
  await WebBrowser.openAuthSessionAsync(url, signedOutUri)
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

/** The signed-in session, or null; suspends until SecureStore has been read. */
export function useSession() {
  use(restored)
  return useSyncExternalStore(subscribe, () => current)
}
