import { useSuspenseQuery } from "@tanstack/react-query"
import { Button, Card, Spinner } from "heroui-native"
import { Suspense, useTransition } from "react"
import { Text, View } from "react-native"

import { signOut } from "#native/lib/session.ts"
import { press } from "#native/lib/telemetry.ts"
import { api } from "@ftll/client"

export default function Home() {
  const [pending, start] = useTransition()

  return (
    <View className="flex-1 justify-between bg-background px-6 pt-safe-offset-16 pb-safe-offset-6">
      <View className="gap-6">
        <Text className="text-4xl font-semibold text-foreground">FTLL</Text>
        <Suspense fallback={<Spinner />}>
          <Account />
        </Suspense>
      </View>
      <Button
        variant="secondary"
        size="lg"
        isDisabled={pending}
        onPress={() => start(() => press("sign_out", signOut))}
      >
        Sign out
      </Button>
    </View>
  )
}

/** The account Argo knows, read through the API so the screen proves the whole path works. */
function Account() {
  const { data: account } = useSuspenseQuery(api.account.get())

  return (
    <Card>
      <Card.Body className="gap-1">
        <Card.Title>{account?.name ?? "Signed in"}</Card.Title>
        <Card.Description>{account?.email}</Card.Description>
      </Card.Body>
    </Card>
  )
}
