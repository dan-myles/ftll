/*
 * The account's app password, the one secret FTLL keeps. It is stored in the
 * app's data folder encrypted by the OS keychain through `safeStorage`, and
 * held in memory once read. Where the OS offers no keychain, it is stored
 * readable only by this user.
 */
import { app, safeStorage } from "electron"
import { readFile, rm, writeFile } from "node:fs/promises"
import path from "node:path"

const file = () => path.join(app.getPath("userData"), "password")

let cached: string | undefined

/** Stores the password, encrypted when the OS can. */
export async function keep(password: string) {
  const data = safeStorage.isEncryptionAvailable()
    ? Buffer.concat([Buffer.from("enc:"), safeStorage.encryptString(password)])
    : Buffer.from(`raw:${password}`)
  await writeFile(file(), data, { mode: 0o600 })
  cached = password
}

/** The stored password, or undefined before anyone has signed in. */
export async function recall() {
  if (cached) {
    return cached
  }
  const data = await readFile(file()).catch(() => null)
  if (!data) {
    return
  }
  const body = data.subarray(4)
  cached =
    data.subarray(0, 4).toString() === "enc:"
      ? safeStorage.decryptString(body)
      : body.toString()
  return cached
}

/** Deletes the stored password. */
export async function forget() {
  cached = undefined
  await rm(file(), { force: true })
}
