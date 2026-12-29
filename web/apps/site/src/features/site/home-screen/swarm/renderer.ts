import { momentAt } from "./clock.ts"
import { DOWN_FRAGMENT, FINISH_FRAGMENT, PRINT_FRAGMENT } from "./print.ts"
import {
  FADE_FRAGMENT,
  NIGHT_FRAGMENT,
  PATH_SIDE,
  SCREEN_VERTEX,
  SPECK_FRAGMENT,
  SPECK_VERTEX,
} from "./shaders.ts"

/*
 * Draws the swarm in raw WebGL2, at one pixel per grain, over what it drew a
 * moment before so that it leaves trails; then prints it at full size with a
 * little glow. It runs only while the page is visible, and holds one still
 * for visitors who ask for reduced motion.
 */

/** A grain's side in CSS pixels. */
const GRAIN = 2
const LEVELS = 6
const SPECKS = 170_000
/** How quickly trails fade, per second. */
const FADE = 7
/** How fast the smoke moves, against the clock. */
const SMOKE = 0.4
/** The still that stands in for the flight: landed, with the name up. */
const STILL = 19

interface Pass {
  at: (name: string) => WebGLUniformLocation | null
  program: WebGLProgram
}

interface Target {
  buffer: WebGLFramebuffer
  height: number
  texture: WebGLTexture
  width: number
}

const link = (gl: WebGL2RenderingContext, vertex: string, fragment: string) => {
  const program = gl.createProgram()
  for (const [type, source] of [
    [gl.VERTEX_SHADER, vertex],
    [gl.FRAGMENT_SHADER, fragment],
  ] as const) {
    const shader = gl.createShader(type)
    if (shader) {
      gl.shaderSource(shader, source)
      gl.compileShader(shader)
      gl.attachShader(program, shader)
    }
  }
  gl.linkProgram(program)
  return program
}

const pass = (gl: WebGL2RenderingContext, program: WebGLProgram): Pass => {
  const seen = new Map<string, WebGLUniformLocation | null>()
  return {
    at: (name) => {
      if (!seen.has(name)) {
        seen.set(name, gl.getUniformLocation(program, name))
      }
      return seen.get(name) ?? null
    },
    program,
  }
}

const target = (
  gl: WebGL2RenderingContext,
  width: number,
  height: number,
  { deep, sharp }: { deep: boolean; sharp: boolean },
): Target => {
  const texture = gl.createTexture()
  const filter = sharp ? gl.NEAREST : gl.LINEAR
  gl.bindTexture(gl.TEXTURE_2D, texture)
  gl.texStorage2D(gl.TEXTURE_2D, 1, deep ? gl.RGBA16F : gl.RGBA8, width, height)
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter)
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter)
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
  const buffer = gl.createFramebuffer()
  gl.bindFramebuffer(gl.FRAMEBUFFER, buffer)
  gl.framebufferTexture2D(
    gl.FRAMEBUFFER,
    gl.COLOR_ATTACHMENT0,
    gl.TEXTURE_2D,
    texture,
    0,
  )
  return { buffer, height, texture, width }
}

/** One long walk along the Lorenz attractor, centred and scaled to about one, as a texture. */
const attractor = (gl: WebGL2RenderingContext) => {
  const count = PATH_SIDE * PATH_SIDE
  const points = new Float32Array(count * 4)
  let [x, y, z] = [0.6, 0.2, 21]
  for (let i = -500; i < count; i += 1) {
    const step = 0.0052
    const dx = 10 * (y - x)
    const dy = x * (28 - z) - y
    const dz = x * y - (8 / 3) * z
    x += dx * step
    y += dy * step
    z += dz * step
    if (i >= 0) {
      points.set([x / 25, (z - 25) / 27, y / 27, 1], i * 4)
    }
  }
  const texture = gl.createTexture()
  gl.bindTexture(gl.TEXTURE_2D, texture)
  gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA32F, PATH_SIDE, PATH_SIDE)
  gl.texSubImage2D(
    gl.TEXTURE_2D,
    0,
    0,
    0,
    PATH_SIDE,
    PATH_SIDE,
    gl.RGBA,
    gl.FLOAT,
    points,
  )
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST)
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST)
  return texture
}

type Programs = Record<
  "down" | "fade" | "finish" | "night" | "print" | "speck",
  WebGLProgram
>

const run = (
  canvas: HTMLCanvasElement,
  gl: WebGL2RenderingContext,
  programs: Programs,
  onReady: () => void,
) => {
  const night = pass(gl, programs.night)
  const fade = pass(gl, programs.fade)
  const speck = pass(gl, programs.speck)
  const print = pass(gl, programs.print)
  const down = pass(gl, programs.down)
  const finish = pass(gl, programs.finish)
  const path = attractor(gl)
  const empty = gl.createVertexArray()
  const deep = gl.getExtension("EXT_color_buffer_float") !== null
  gl.getExtension("OES_texture_float_linear")

  const reduce = matchMedia("(prefers-reduced-motion: reduce)")
  const look = { force: 0, live: 0, tx: 0, ty: 0, x: 0, y: 0 }
  const gust = { at: -100, x: 0, y: 0 }
  // `#12` in the address opens the page twelve seconds in.
  let time = Number(location.hash.slice(1)) || 0
  let step = 1 / 60
  let cell = 1
  let sky: Target | null = null
  /** The swarm as it was, and as it is: they swap each frame. */
  let past: Target | null = null
  let swarm: Target | null = null
  let sheet: Target | null = null
  let glow: Target[] = []
  let last = 0
  let frame = 0
  let ready = false

  const free = () => {
    for (const image of [sky, past, swarm, sheet, ...glow]) {
      if (image) {
        gl.deleteFramebuffer(image.buffer)
        gl.deleteTexture(image.texture)
      }
    }
  }

  const resize = () => {
    const scale = Math.min(devicePixelRatio || 1, 2)
    const width = Math.max(8, Math.round(canvas.clientWidth * scale))
    const height = Math.max(8, Math.round(canvas.clientHeight * scale))
    if (swarm && canvas.width === width && canvas.height === height) {
      return
    }
    canvas.width = width
    canvas.height = height
    cell = Math.max(2, Math.round(GRAIN * scale))
    free()
    const across = Math.ceil(width / cell)
    const up = Math.ceil(height / cell)
    const small = { deep, sharp: true }
    sky = target(gl, across, up, small)
    past = target(gl, across, up, small)
    swarm = target(gl, across, up, small)
    sheet = target(gl, width, height, { deep, sharp: false })
    glow = Array.from({ length: LEVELS }, (_, i) =>
      target(
        gl,
        Math.max(1, Math.floor(width / 2 ** (i + 1))),
        Math.max(1, Math.floor(height / 2 ** (i + 1))),
        { deep, sharp: false },
      ),
    )
  }

  const aim = (into: Target | null, to: Pass) => {
    gl.bindFramebuffer(gl.FRAMEBUFFER, into?.buffer ?? null)
    gl.viewport(
      0,
      0,
      into?.width ?? canvas.width,
      into?.height ?? canvas.height,
    )
    gl.useProgram(to.program)
  }

  const feed = (to: Pass, name: string, unit: number, from: WebGLTexture) => {
    gl.activeTexture(gl.TEXTURE0 + unit)
    gl.bindTexture(gl.TEXTURE_2D, from)
    gl.uniform1i(to.at(name), unit)
  }

  const flock = (from: Target, into: Target, name: number) => {
    const aspect = canvas.width / canvas.height
    const now = momentAt(time)
    const keep = Math.exp(-FADE * step)
    aim(into, fade)
    feed(fade, "u_image", 0, from.texture)
    gl.uniform1f(fade.at("u_keep"), keep)
    gl.drawArrays(gl.TRIANGLES, 0, 3)

    gl.enable(gl.BLEND)
    gl.blendFunc(gl.ONE, gl.ONE)
    gl.useProgram(speck.program)
    feed(speck, "u_path", 0, path)
    // The same swarm on a smaller drawing piles up, so each speck weighs less.
    const size = (into.height * Math.min(1, aspect * 0.86)) / 450
    gl.uniform1f(speck.at("u_weight"), Math.min(1.6, size ** 1.8) * (1 - keep))
    gl.uniform1f(speck.at("u_time"), time)
    gl.uniform1f(speck.at("u_landing"), now.landing)
    gl.uniform1f(speck.at("u_leaving"), now.leaving)
    gl.uniform1f(speck.at("u_name"), name)
    gl.uniform1f(speck.at("u_aspect"), aspect)
    gl.uniform1f(speck.at("u_gust"), time - gust.at)
    gl.uniform2f(speck.at("u_gust_at"), gust.x * aspect, gust.y)
    gl.uniform2f(speck.at("u_size"), into.width, into.height)
    gl.uniform3f(speck.at("u_pointer"), look.x * aspect, look.y, look.live)
    gl.drawArrays(gl.POINTS, 0, SPECKS)
    gl.disable(gl.BLEND)
  }

  const draw = () => {
    if (!(sky && past && swarm && sheet)) {
      return
    }
    ;[past, swarm] = [swarm, past]
    const { name } = momentAt(time)
    gl.disable(gl.BLEND)
    gl.bindVertexArray(empty)

    aim(sky, night)
    gl.uniform1f(night.at("u_time"), time * SMOKE)
    gl.uniform1f(night.at("u_aspect"), canvas.width / canvas.height)
    gl.uniform2f(night.at("u_look"), look.x, look.y)
    gl.drawArrays(gl.TRIANGLES, 0, 3)
    flock(past, swarm, name)

    aim(sheet, print)
    feed(print, "u_image", 0, sky.texture)
    feed(print, "u_swarm", 1, swarm.texture)
    gl.uniform1f(print.at("u_cell"), cell)
    gl.uniform1f(print.at("u_time"), time * SMOKE)
    // The chrome waits for the specks to land, and goes before they do.
    gl.uniform1f(print.at("u_name"), Math.max(0, name * 1.7 - 0.7))
    gl.uniform2f(print.at("u_screen"), canvas.width, canvas.height)
    gl.drawArrays(gl.TRIANGLES, 0, 3)

    let from = sheet
    for (const level of glow) {
      aim(level, down)
      feed(down, "u_image", 0, from.texture)
      gl.uniform2f(down.at("u_texel"), 1 / from.width, 1 / from.height)
      gl.drawArrays(gl.TRIANGLES, 0, 3)
      from = level
    }
    aim(null, finish)
    feed(finish, "u_image", 0, sheet.texture)
    feed(finish, "u_near", 1, (glow[3] ?? sheet).texture)
    feed(finish, "u_far", 2, from.texture)
    gl.drawArrays(gl.TRIANGLES, 0, 3)

    if (!ready) {
      ready = true
      onReady()
    }
  }

  const running = () => !(document.hidden || reduce.matches)

  const tick = (now: number) => {
    const dt = last ? Math.min((now - last) / 1000, 0.1) : 0
    last = now
    time += dt
    step = dt
    const k = 1 - Math.exp(-4 * dt)
    look.x += (look.tx - look.x) * k
    look.y += (look.ty - look.y) * k
    look.live += (look.force - look.live) * (1 - Math.exp(-2 * dt))
    draw()
    frame = running() ? requestAnimationFrame(tick) : 0
  }

  const wake = () => {
    if (reduce.matches) {
      time = STILL
      step = 1
      draw()
    } else if (!frame && running()) {
      last = 0
      frame = requestAnimationFrame(tick)
    }
  }

  const onMove = (event: PointerEvent) => {
    look.tx = (event.clientX / innerWidth) * 2 - 1
    look.ty = 1 - (event.clientY / innerHeight) * 2
    look.force = 1
  }
  const onLeave = () => {
    look.force = 0
  }
  // A press sends a ring of wind through the swarm.
  const onPress = (event: PointerEvent) => {
    gust.at = time
    gust.x = (event.clientX / innerWidth) * 2 - 1
    gust.y = 1 - (event.clientY / innerHeight) * 2
  }
  const onLift = (event: PointerEvent) => {
    if (event.pointerType !== "mouse") {
      onLeave()
    }
  }
  const onLost = (event: Event) => {
    event.preventDefault()
    cancelAnimationFrame(frame)
    frame = 0
  }

  const sizes = new ResizeObserver(() => {
    resize()
    draw()
  })
  resize()
  sizes.observe(canvas)
  document.addEventListener("visibilitychange", wake)
  reduce.addEventListener("change", wake)
  addEventListener("pointermove", onMove, { passive: true })
  addEventListener("pointerup", onLift, { passive: true })
  document.documentElement.addEventListener("pointerleave", onLeave)
  canvas.addEventListener("pointerdown", onPress)
  canvas.addEventListener("webglcontextlost", onLost)
  wake()

  return () => {
    cancelAnimationFrame(frame)
    sizes.disconnect()
    document.removeEventListener("visibilitychange", wake)
    reduce.removeEventListener("change", wake)
    removeEventListener("pointermove", onMove)
    removeEventListener("pointerup", onLift)
    document.documentElement.removeEventListener("pointerleave", onLeave)
    canvas.removeEventListener("pointerdown", onPress)
    canvas.removeEventListener("webglcontextlost", onLost)
    free()
    gl.deleteTexture(path)
  }
}

/** Starts the swarm on `canvas`; the returned function stops it. `null` without WebGL2. */
export const mount = (canvas: HTMLCanvasElement, onReady: () => void) => {
  const gl = canvas.getContext("webgl2", {
    alpha: false,
    antialias: false,
    powerPreference: "high-performance",
  })
  if (!gl) {
    return null
  }
  const programs = {
    down: link(gl, SCREEN_VERTEX, DOWN_FRAGMENT),
    fade: link(gl, SCREEN_VERTEX, FADE_FRAGMENT),
    finish: link(gl, SCREEN_VERTEX, FINISH_FRAGMENT),
    night: link(gl, SCREEN_VERTEX, NIGHT_FRAGMENT),
    print: link(gl, SCREEN_VERTEX, PRINT_FRAGMENT),
    speck: link(gl, SPECK_VERTEX, SPECK_FRAGMENT),
  }
  // Asking whether a program linked waits for the driver, so where the driver
  // can say it has finished in the background, ask that first.
  const parallel = gl.getExtension("KHR_parallel_shader_compile")
  let stop: (() => void) | null = null
  let wait = 0
  const ready = () => {
    const all = Object.values(programs)
    if (
      parallel &&
      all.some(
        (p) =>
          gl.getProgramParameter(p, parallel.COMPLETION_STATUS_KHR) !== true,
      )
    ) {
      wait = requestAnimationFrame(ready)
      return
    }
    const broken = all.find(
      (p) => gl.getProgramParameter(p, gl.LINK_STATUS) !== true,
    )
    if (broken) {
      for (const shader of gl.getAttachedShaders(broken) ?? []) {
        console.error(gl.getShaderInfoLog(shader))
      }
      console.error(gl.getProgramInfoLog(broken))
      return
    }
    stop = run(canvas, gl, programs, onReady)
  }
  wait = requestAnimationFrame(ready)
  return () => {
    cancelAnimationFrame(wait)
    stop?.()
  }
}
