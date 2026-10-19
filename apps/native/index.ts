// Order matters: WorkOS needs the crypto polyfill, and telemetry and Sentry
// start before Expo Router loads any route, so they see everything it does.
import "#native/lib/crypto.ts"
import "#native/lib/telemetry.ts"
import "#native/lib/sentry.ts"
import "expo-router/entry"
