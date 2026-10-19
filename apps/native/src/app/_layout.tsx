import type { ErrorBoundaryProps } from "expo-router"

import "#native/styles/globals.css"
import { Stack } from "expo-router"
import { StatusBar } from "expo-status-bar"
import { Button, HeroUINativeProvider, Spinner } from "heroui-native"
import { Suspense } from "react"
import { Text, View } from "react-native"
import { GestureHandlerRootView } from "react-native-gesture-handler"
import { SafeAreaListener } from "react-native-safe-area-context"
import { Uniwind } from "uniwind"

import { ApiProvider } from "#native/components/providers/api.provider.tsx"
import { report } from "#native/lib/sentry.ts"
import { useSession } from "#native/lib/session.ts"
import { navigated } from "#native/lib/telemetry.ts"

/*
 * The root of every screen. Signed-in screens live in `(app)`, and
 * `sign-in` is the only screen for everyone else; Expo Router's protected
 * groups switch between them as the session changes, so no screen redirects
 * itself. `auth/*` stays reachable either way, for AuthKit's callbacks.
 */
export default function RootLayout() {
  return (
    <GestureHandlerRootView style={{ flex: 1 }}>
      <SafeAreaListener onChange={({ insets }) => Uniwind.updateInsets(insets)}>
        <HeroUINativeProvider>
          {/* oxlint-disable-next-line react/style-prop-object -- expo-status-bar's `style` is a color scheme, not a style object. */}
          <StatusBar style="auto" />
          <Suspense fallback={<Loading />}>
            <Navigation />
          </Suspense>
        </HeroUINativeProvider>
      </SafeAreaListener>
    </GestureHandlerRootView>
  )
}

function Navigation() {
  const session = useSession()

  return (
    <ApiProvider key={session?.user.id ?? "signed-out"}>
      <Stack
        screenOptions={{ headerShown: false }}
        screenListeners={({ route }) => ({
          focus: () => navigated(route.name),
        })}
      >
        <Stack.Protected guard={session !== null}>
          <Stack.Screen name="(app)" />
        </Stack.Protected>
        <Stack.Protected guard={session === null}>
          <Stack.Screen name="sign-in" />
        </Stack.Protected>
      </Stack>
    </ApiProvider>
  )
}

function Loading() {
  return (
    <View className="flex-1 items-center justify-center bg-background">
      <Spinner />
    </View>
  )
}

/** Expo Router renders this when a screen throws, with `retry` to render it again. */
export function ErrorBoundary({ error, retry }: ErrorBoundaryProps) {
  report(error)

  return (
    <View className="flex-1 justify-center gap-4 bg-background px-6">
      <Text className="text-2xl font-semibold text-foreground">
        Something went wrong
      </Text>
      <Text className="text-base text-muted">{error.message}</Text>
      <Button onPress={retry}>Try again</Button>
    </View>
  )
}
