import { Film } from "./film/index.tsx"

/** The landing page: a short film on a loop, and one line. */
export function HomeScreen() {
  return (
    <main className="grid min-h-svh content-end justify-items-center">
      <Film />
      <h1 className="coming">
        <span className="sr-only">FTLL. </span>Something is coming
      </h1>
    </main>
  )
}
