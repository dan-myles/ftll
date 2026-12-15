import { MobiusStill } from "./still.tsx"

/*
 * Figure 1: the band. The server renders the still frame. A moment after the
 * page has loaded, once the browser is idle, the WebGL renderer loads as its
 * own chunk and fades in over it, so its setup never competes with the first
 * paint or with hydration. Visitors who ask for reduced motion keep the still
 * frame, and so does a browser without WebGL2.
 */

/** How long after load the band waits before it starts, at least. */
const SETTLE = 1500

/** Runs `run` once the page has loaded, settled and the browser is idle. */
const afterLoad = (run: () => void) => {
  const later = () => {
    setTimeout(() => {
      if ("requestIdleCallback" in globalThis) {
        requestIdleCallback(run, { timeout: 3000 })
      } else {
        run()
      }
    }, SETTLE)
  }
  if (document.readyState === "complete") {
    later()
  } else {
    addEventListener("load", later, { once: true })
  }
}

/** Starts the live band on the canvas, and returns what stops it. */
function animate(canvas: HTMLCanvasElement) {
  const figure = canvas.parentElement
  let stop: (() => void) | null = null
  let stopped = false
  const start = async () => {
    const { mount } = await import("./renderer.ts")
    if (stopped || !figure) {
      return
    }
    stop = mount(canvas, {
      onLost: () => {
        delete figure.dataset.live
      },
      onReady: () => {
        figure.dataset.live = ""
      },
    })
  }
  if (figure && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
    afterLoad(() => {
      void start()
    })
  }
  return () => {
    stopped = true
    stop?.()
  }
}

export function MobiusFigure() {
  return (
    <figure className="mobius">
      <MobiusStill />
      <canvas aria-hidden="true" className="mobius-live" ref={animate} />
      <figcaption className="caption mobius-caption">
        Fig. 1. A Möbius band: one surface, one edge.
      </figcaption>
    </figure>
  )
}
