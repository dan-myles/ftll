import type { Shot } from "./reel.ts"

import { DOWN_FRAGMENT, FINISH_FRAGMENT, PRINT_FRAGMENT } from "./print.ts"
import { EVERY, SWARM, frameAt } from "./reel.ts"
import {
  GRAIN_FRAGMENT,
  GRAIN_VERTEX,
  SCENE_FRAGMENT,
  SCREEN_VERTEX,
} from "./scenes.ts"

/*
 * Projects the film in raw WebGL2. A vision is drawn at one pixel per grain,
 * printed at full size, and given a little glow. It runs only while the page
 * is visible, and holds one still for visitors who ask for reduced motion.
 */

/** A grain's side in CSS pixels, on wide screens and on narrow ones. */
const GRAIN = 2.5
const SMALL_GRAIN = 2
const LEVELS = 6
/** How fast things move inside a vision, against the clock. */
const PACE = 0.36
/** Grains of sand on the attractor. */
const SAND = 120_000
/** The still that stands in for the film: the first vision, fully up. */
const STILL = 4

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

/** One long walk along the Lorenz attractor, centred and scaled to about one. */
const attractor = () => {
  const points = new Float32Array(SAND * 3)
  let [x, y, z] = [0.6, 0.2, 21]
  for (let i = -500; i < SAND; i += 1) {
    const step = 0.0052
    const dx = 10 * (y - x)
    const dy = x * (28 - z) - y
    const dz = x * y - (8 / 3) * z
    x += dx * step
    y += dy * step
    z += dz * step
    if (i >= 0) {
      points.set([x / 25, (z - 25) / 27, y / 27], i * 3)
    }
  }
  return points
}

const sand = (gl: WebGL2RenderingContext, program: WebGLProgram) => {
  const vao = gl.createVertexArray()
  gl.bindVertexArray(vao)
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer())
  gl.bufferData(gl.ARRAY_BUFFER, attractor(), gl.STATIC_DRAW)
  const at = gl.getAttribLocation(program, "a_at")
  gl.enableVertexAttribArray(at)
  gl.vertexAttribPointer(at, 3, gl.FLOAT, false, 0, 0)
  gl.bindVertexArray(null)
  return vao
}

type Programs = Record<
  "down" | "finish" | "grain" | "print" | "scene",
  WebGLProgram
>

const run = (
  canvas: HTMLCanvasElement,
  gl: WebGL2RenderingContext,
  programs: Programs,
  onReady: () => void,
) => {
  const scene = pass(gl, programs.scene)
  const grain = pass(gl, programs.grain)
  const print = pass(gl, programs.print)
  const down = pass(gl, programs.down)
  const finish = pass(gl, programs.finish)
  const grains = sand(gl, programs.grain)
  const empty = gl.createVertexArray()
  const deep = gl.getExtension("EXT_color_buffer_float") !== null
  gl.getExtension("OES_texture_float_linear")

  const reduce = matchMedia("(prefers-reduced-motion: reduce)")
  const look = { tx: 0, ty: 0, x: 0, y: 0 }
  // `#12` in the address opens the film twelve seconds in.
  let time = Number(location.hash.slice(1)) || 0
  let cell = 1
  /** The vision that is leaving, and the one that is here. */
  let past: Target | null = null
  let vision: Target | null = null
  let sheet: Target | null = null
  let glow: Target[] = []
  /** The film's own clock, which a press hurries along. */
  let film = time
  let hurry = 1
  let hurried = 0
  let last = 0
  let frame = 0
  let ready = false

  const free = () => {
    for (const image of [past, vision, sheet, ...glow]) {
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
    if (vision && canvas.width === width && canvas.height === height) {
      return
    }
    canvas.width = width
    canvas.height = height
    const side = canvas.clientWidth < 700 ? SMALL_GRAIN : GRAIN
    cell = Math.max(2, Math.round(side * scale))
    free()
    const across = Math.ceil(width / cell)
    const up = Math.ceil(height / cell)
    past = target(gl, across, up, { deep, sharp: false })
    vision = target(gl, across, up, { deep, sharp: false })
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

  const feed = (to: Pass, name: string, unit: number, from: Target) => {
    gl.activeTexture(gl.TEXTURE0 + unit)
    gl.bindTexture(gl.TEXTURE_2D, from.texture)
    gl.uniform1i(to.at(name), unit)
  }

  const see = (into: Target, shot: Shot) => {
    const aspect = canvas.width / canvas.height
    aim(into, scene)
    gl.uniform1f(scene.at("u_time"), time * PACE)
    gl.uniform1f(scene.at("u_part"), shot.part)
    gl.uniform1f(scene.at("u_aspect"), aspect)
    gl.uniform1f(scene.at("u_flip"), shot.flip)
    gl.uniform2f(scene.at("u_focus"), ...shot.focus)
    gl.uniform1i(scene.at("u_scene"), shot.scene)
    gl.uniform2f(scene.at("u_look"), look.x, look.y)
    gl.drawArrays(gl.TRIANGLES, 0, 3)
    if (shot.scene !== SWARM) {
      return
    }
    // The same sand on a smaller drawing piles up, so each grain weighs less.
    const across = (into.height * Math.min(1, aspect * 0.86)) / 360
    gl.enable(gl.BLEND)
    gl.blendFunc(gl.ONE, gl.ONE)
    gl.useProgram(grain.program)
    gl.bindVertexArray(grains)
    gl.uniform1f(grain.at("u_time"), time * PACE)
    gl.uniform1f(grain.at("u_part"), shot.part)
    gl.uniform1f(grain.at("u_aspect"), aspect)
    gl.uniform1f(grain.at("u_flip"), shot.flip)
    gl.uniform1f(grain.at("u_gain"), Math.min(1.25, across ** 1.5))
    gl.uniform1f(grain.at("u_count"), SAND)
    gl.drawArrays(gl.POINTS, 0, SAND)
    gl.bindVertexArray(empty)
    gl.disable(gl.BLEND)
  }

  const draw = () => {
    if (!(past && vision && sheet)) {
      return
    }
    const now = frameAt(film)
    gl.disable(gl.BLEND)
    gl.bindVertexArray(empty)
    if (now.from) {
      see(past, now.from)
    }
    see(vision, now.to)

    aim(sheet, print)
    feed(print, "u_image", 0, now.from ? past : vision)
    feed(print, "u_next", 1, vision)
    gl.uniform1f(print.at("u_take"), now.take)
    gl.uniform1f(print.at("u_cell"), cell)
    gl.uniform1f(print.at("u_time"), time * PACE)
    gl.uniform1f(print.at("u_name"), now.name)
    gl.uniform2f(print.at("u_screen"), canvas.width, canvas.height)
    gl.drawArrays(gl.TRIANGLES, 0, 3)

    let from = sheet
    for (const level of glow) {
      aim(level, down)
      feed(down, "u_image", 0, from)
      gl.uniform2f(down.at("u_texel"), 1 / from.width, 1 / from.height)
      gl.drawArrays(gl.TRIANGLES, 0, 3)
      from = level
    }
    aim(null, finish)
    feed(finish, "u_image", 0, sheet)
    feed(finish, "u_near", 1, glow[3] ?? sheet)
    feed(finish, "u_far", 2, from)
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
    // A press carries the film to its next vision, without a jump.
    const rate = film < hurried ? 5 : 1
    hurry += (rate - hurry) * (1 - Math.exp(-2.5 * dt))
    film += dt * hurry
    const k = 1 - Math.exp(-1.6 * dt)
    look.x += (look.tx - look.x) * k
    look.y += (look.ty - look.y) * k
    draw()
    frame = running() ? requestAnimationFrame(tick) : 0
  }

  const wake = () => {
    if (reduce.matches) {
      time = STILL
      film = STILL
      draw()
    } else if (!frame && running()) {
      last = 0
      frame = requestAnimationFrame(tick)
    }
  }

  const onMove = (event: PointerEvent) => {
    look.tx = (event.clientX / innerWidth) * 2 - 1
    look.ty = 1 - (event.clientY / innerHeight) * 2
  }
  // A press moves on to the next vision.
  const onPress = () => {
    hurried = Math.max(hurried, film) + EVERY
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
  canvas.addEventListener("pointerdown", onPress)
  canvas.addEventListener("webglcontextlost", onLost)
  wake()

  return () => {
    cancelAnimationFrame(frame)
    sizes.disconnect()
    document.removeEventListener("visibilitychange", wake)
    reduce.removeEventListener("change", wake)
    removeEventListener("pointermove", onMove)
    canvas.removeEventListener("pointerdown", onPress)
    canvas.removeEventListener("webglcontextlost", onLost)
    free()
  }
}

/** Starts the film on `canvas`; the returned function stops it. `null` without WebGL2. */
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
    finish: link(gl, SCREEN_VERTEX, FINISH_FRAGMENT),
    grain: link(gl, GRAIN_VERTEX, GRAIN_FRAGMENT),
    print: link(gl, SCREEN_VERTEX, PRINT_FRAGMENT),
    scene: link(gl, SCREEN_VERTEX, SCENE_FRAGMENT),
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
