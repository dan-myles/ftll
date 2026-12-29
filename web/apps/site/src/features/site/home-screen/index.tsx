import { Swarm } from "./swarm/index.tsx"

/** The landing page: a swarm that settles into the Lorenz attractor, and one line. */
export function HomeScreen() {
  return (
    <main className="grid min-h-svh content-end justify-items-center">
      <Swarm />
      <h1 className="coming">
        <span className="sr-only">FTLL. </span>Something is coming
      </h1>
    </main>
  )
}
