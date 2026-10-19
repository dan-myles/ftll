import { Spinner } from "@ftll/ui/components/spinner"

/** The router's default pending component: a spinner in the page frame. */
export function Pending() {
  return (
    <main className="grid flex-1 place-items-center px-6">
      <Spinner className="size-5 text-muted-foreground" />
    </main>
  )
}
