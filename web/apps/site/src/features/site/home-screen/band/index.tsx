/*
 * The band, behind everything on the page. Its renderer is its own chunk, so
 * the words paint first; the canvas fades in from black with its first frame.
 */
function animate(canvas: HTMLCanvasElement) {
  let stop: (() => void) | null = null
  let stopped = false
  const start = async () => {
    const { mount } = await import("./renderer.ts")
    if (!stopped) {
      stop = mount(canvas, () => {
        canvas.dataset.live = ""
      })
    }
  }
  void start()
  return () => {
    stopped = true
    stop?.()
  }
}

export function Band() {
  return <canvas aria-hidden="true" className="band" ref={animate} />
}
