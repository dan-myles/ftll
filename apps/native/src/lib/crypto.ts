import { digest, getRandomValues } from "expo-crypto"

/*
 * React Native has no WebCrypto. WorkOS's SDK draws PKCE verifiers and state
 * from `crypto.getRandomValues` and hashes the challenge with
 * `crypto.subtle.digest("SHA-256")`, which expo-crypto implements natively.
 * `index.ts` imports this before any route loads.
 */
globalThis.crypto ??= {
  getRandomValues,
  subtle: { digest },
} as unknown as Crypto
