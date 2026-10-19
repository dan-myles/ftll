import { Button } from "heroui-native"
import { useTransition } from "react"
import { Text, View } from "react-native"

import { signIn } from "#native/lib/session.ts"
import { press } from "#native/lib/telemetry.ts"

export default function SignIn() {
  const [pending, start] = useTransition()

  return (
    <View className="flex-1 justify-between bg-background px-6 pt-safe-offset-16 pb-safe-offset-6">
      <View className="gap-3">
        <Text className="text-4xl font-semibold text-foreground">FTLL</Text>
        <Text className="text-lg text-muted">Sign in to continue.</Text>
      </View>
      <Button
        size="lg"
        isDisabled={pending}
        onPress={() => start(() => press("sign_in", signIn))}
      >
        {pending ? "Signing in…" : "Sign in"}
      </Button>
    </View>
  )
}
