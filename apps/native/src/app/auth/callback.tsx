import type { Callback } from "#native/lib/session.ts"
import type { ErrorBoundaryProps } from "expo-router"

import { Redirect, router, useLocalSearchParams } from "expo-router"
import { Button } from "heroui-native"
import { use } from "react"
import { Text, View } from "react-native"

import { report } from "#native/lib/sentry.ts"
import { complete } from "#native/lib/session.ts"

/**
 * Where AuthKit returns when the system hands the callback to the app as a
 * link, as Android may; the sign-in screen's browser session usually
 * completes it first, and both await the same exchange.
 */
export default function AuthCallback() {
  use(complete(useLocalSearchParams<Callback & Record<string, string>>()))
  return <Redirect href="/" />
}

/** A failed callback stays failed, so offer a fresh sign-in rather than a retry. */
export function ErrorBoundary({ error }: ErrorBoundaryProps) {
  report(error)

  return (
    <View className="flex-1 justify-center gap-4 bg-background px-6">
      <Text className="text-2xl font-semibold text-foreground">
        Sign-in did not finish
      </Text>
      <Text className="text-base text-muted">{error.message}</Text>
      <Button onPress={() => router.replace("/")}>Back to sign in</Button>
    </View>
  )
}
