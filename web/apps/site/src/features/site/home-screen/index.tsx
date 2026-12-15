import { DESCRIPTION } from "#site/lib/page.ts"

import { Ledger } from "./ledger.tsx"
import { MobiusFigure } from "./mobius-figure/index.tsx"
import { Wordmark } from "./wordmark.tsx"

/*
 * The landing page: one screen, laid out like the cover of an instrument's
 * manual. A hairline frame holds the wordmark, figure 1 (the Möbius band)
 * and the line that says something is coming, and little else: the public
 * voice is deliberately spare.
 */
export function HomeScreen() {
  return (
    <main className="flex min-h-svh p-3 sm:p-6 lg:p-8">
      <div className="frame grid min-h-full flex-1 grid-rows-[auto_auto_1fr] gap-y-6 p-5 sm:p-8 lg:grid-cols-[minmax(0,5fr)_minmax(0,7fr)] lg:grid-rows-[auto_1fr] lg:gap-x-10 lg:p-10">
        <span aria-hidden="true" className="ticks" />
        <header className="flex items-start justify-between gap-6 lg:col-span-2">
          <Wordmark className="h-4.5 w-auto sm:h-5" />
          <p className="caption text-ink-3">Very experimental</p>
        </header>
        <div className="relative aspect-square max-h-[56svh] min-h-0 w-full justify-self-center lg:col-start-2 lg:row-start-2 lg:aspect-auto lg:max-h-none">
          <MobiusFigure />
        </div>
        <section
          aria-labelledby="coming"
          className="flex flex-col justify-between gap-8 lg:col-start-1 lg:row-start-2 lg:justify-end lg:pb-1"
        >
          <div className="flex flex-col gap-4">
            <h1
              className="max-w-[12ch] text-[2.75rem] leading-[1] font-medium tracking-[-0.03em] sm:text-6xl lg:text-7xl"
              id="coming"
            >
              Something is coming.
            </h1>
            <p className="max-w-md text-base leading-6 text-ink-2 sm:text-lg sm:leading-7">
              {DESCRIPTION}
            </p>
          </div>
          <Ledger />
        </section>
      </div>
    </main>
  )
}
