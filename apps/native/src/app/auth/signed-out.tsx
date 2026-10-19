import { Redirect } from "expo-router"

/** Where WorkOS returns after ending the session; the session is already gone. */
export default function SignedOut() {
  return <Redirect href="/" />
}
