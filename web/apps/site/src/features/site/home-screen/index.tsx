import { Band } from "./band/index.tsx"

/** The landing page: the band, and one line. */
export function HomeScreen() {
  return (
    <main className="grid min-h-svh place-items-end justify-center">
      <Band />
      <h1 className="coming">Something is coming.</h1>
    </main>
  )
}
