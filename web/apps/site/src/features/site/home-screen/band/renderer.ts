import { NEBULA_FRAGMENT, PRINT_FRAGMENT } from "./nebula.ts"
import {
  ACROSS,
  AROUND,
  DOWN_FRAGMENT,
  FINISH_FRAGMENT,
  MOTE_FRAGMENT,
  MOTE_VERTEX,
  MOTES,
  SCREEN_VERTEX,
  SEGMENTS,
  SKIN_FRAGMENT,
  SKIN_VERTEX,
  THREAD_FRAGMENT,
  THREAD_VERTEX,
  THREADS,
  UP_FRAGMENT,
} from "./shaders.ts"

/*
 * Draws the page in raw WebGL2: the nebula, then the band's skin, threads and
 * motes into a multisampled high-range image, then bloom, then the screen. It runs only while the page
 * is visible, lowers its own resolution when a device can't keep up, and
 * holds one still frame for visitors who ask for reduced motion.
 */

/** Radians per second the loop turns, and where it starts. */
const SPIN = 0.085
const START = 2.35
/** How far back the loop leans, and how far the pointer sways it. */
const TILT = -1.12
/** On a tall screen the loop faces the visitor more, so it fills the height. */
const TALL_TILT = -0.72
const SWAY = 0.16
/** Seconds the band takes to draw itself in. */
const WAKE = 3.2
/** Seconds into the motion that reduced motion's still frame is taken from. */
const STILL = 14
const LEVELS = 6
/** The clouds' width in pixels, and how many frames each drawing of them lasts. */
const CLOUDS = 720
const CLOUD_FRAMES = 2

type Locate = (name: string) => WebGLUniformLocation | null

interface Pass {
  at: Locate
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

/** The skin's grid: `AROUND` steps along the loop, `ACROSS` over it. */
const grid = (gl: WebGL2RenderingContext, program: WebGLProgram) => {
  const points = new Float32Array((AROUND + 1) * (ACROSS + 1) * 2)
  const faces = new Uint32Array(AROUND * ACROSS * 6)
  let p = 0
  let f = 0
  for (let i = 0; i <= AROUND; i += 1) {
    for (let j = 0; j <= ACROSS; j += 1) {
      points[p] = (i / AROUND) * Math.PI * 2
      points[p + 1] = (j / ACROSS) * 2 - 1
      p += 2
      if (i < AROUND && j < ACROSS) {
        const a = i * (ACROSS + 1) + j
        const b = a + ACROSS + 1
        faces.set([a, b, a + 1, a + 1, b, b + 1], f)
        f += 6
      }
    }
  }
  const vao = gl.createVertexArray()
  gl.bindVertexArray(vao)
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer())
  gl.bufferData(gl.ARRAY_BUFFER, points, gl.STATIC_DRAW)
  const at = gl.getAttribLocation(program, "a_uv")
  gl.enableVertexAttribArray(at)
  gl.vertexAttribPointer(at, 2, gl.FLOAT, false, 0, 0)
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer())
  gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, faces, gl.STATIC_DRAW)
  gl.bindVertexArray(null)
  return { count: faces.length, vao }
}

const target = (
  gl: WebGL2RenderingContext,
  width: number,
  height: number,
  deep: boolean,
): Target => {
  const texture = gl.createTexture()
  gl.bindTexture(gl.TEXTURE_2D, texture)
  gl.texStorage2D(gl.TEXTURE_2D, 1, deep ? gl.RGBA16F : gl.RGBA8, width, height)
  for (const [key, value] of [
    [gl.TEXTURE_MIN_FILTER, gl.LINEAR],
    [gl.TEXTURE_MAG_FILTER, gl.LINEAR],
    [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE],
    [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE],
  ] as const) {
    gl.texParameteri(gl.TEXTURE_2D, key, value)
  }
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

/** Every image a frame passes through, sized to the canvas. */
const stage = (
  gl: WebGL2RenderingContext,
  width: number,
  height: number,
  deep: boolean,
) => {
  const scene = target(gl, width, height, deep)
  const small = Math.min(1, CLOUDS / Math.max(width, height))
  const clouds = target(
    gl,
    Math.max(1, Math.round(width * small)),
    Math.max(1, Math.round(height * small)),
    deep,
  )
  const levels: Target[] = []
  for (let i = 1; i <= LEVELS; i += 1) {
    levels.push(
      target(
        gl,
        Math.max(1, Math.floor(width / 2 ** i)),
        Math.max(1, Math.floor(height / 2 ** i)),
        deep,
      ),
    )
  }
  const format = deep ? gl.RGBA16F : gl.RGBA8
  const offered: unknown = gl.getInternalformatParameter(
    gl.RENDERBUFFER,
    format,
    gl.SAMPLES,
  )
  const samples =
    offered instanceof Int32Array ? Math.min(4, offered[0] ?? 0) : 0
  const smooth = gl.createFramebuffer()
  const ink = gl.createRenderbuffer()
  const depth = gl.createRenderbuffer()
  gl.bindFramebuffer(gl.FRAMEBUFFER, smooth)
  gl.bindRenderbuffer(gl.RENDERBUFFER, ink)
  gl.renderbufferStorageMultisample(
    gl.RENDERBUFFER,
    samples,
    format,
    width,
    height,
  )
  gl.framebufferRenderbuffer(
    gl.FRAMEBUFFER,
    gl.COLOR_ATTACHMENT0,
    gl.RENDERBUFFER,
    ink,
  )
  gl.bindRenderbuffer(gl.RENDERBUFFER, depth)
  gl.renderbufferStorageMultisample(
    gl.RENDERBUFFER,
    samples,
    gl.DEPTH_COMPONENT24,
    width,
    height,
  )
  gl.framebufferRenderbuffer(
    gl.FRAMEBUFFER,
    gl.DEPTH_ATTACHMENT,
    gl.RENDERBUFFER,
    depth,
  )
  return {
    clouds,
    free: () => {
      for (const { buffer, texture } of [clouds, scene, ...levels]) {
        gl.deleteFramebuffer(buffer)
        gl.deleteTexture(texture)
      }
      gl.deleteFramebuffer(smooth)
      gl.deleteRenderbuffer(ink)
      gl.deleteRenderbuffer(depth)
    },
    levels,
    scene,
    smooth,
  }
}

const run = (
  canvas: HTMLCanvasElement,
  gl: WebGL2RenderingContext,
  programs: Record<
    "down" | "finish" | "mote" | "nebula" | "print" | "skin" | "thread" | "up",
    WebGLProgram
  >,
  onReady: () => void,
) => {
  const skin = pass(gl, programs.skin)
  const thread = pass(gl, programs.thread)
  const mote = pass(gl, programs.mote)
  const down = pass(gl, programs.down)
  const up = pass(gl, programs.up)
  const finish = pass(gl, programs.finish)
  const nebula = pass(gl, programs.nebula)
  const print = pass(gl, programs.print)
  const mesh = grid(gl, programs.skin)
  const empty = gl.createVertexArray()
  const deep = gl.getExtension("EXT_color_buffer_float") !== null
  gl.getExtension("OES_texture_float_linear")

  const reduce = matchMedia("(prefers-reduced-motion: reduce)")
  const pointer = { force: 0, live: 0, tx: 0, ty: 0, x: 0, y: 0 }
  let images: ReturnType<typeof stage> | null = null
  let quality = 1
  let slow = 0
  let drawn = 0
  let time = 0
  let last = 0
  let frame = 0
  let ready = false

  const running = () => !(document.hidden || reduce.matches)

  /** Half the view's width and height, in units of the loop's radius. */
  const view = () => {
    const wide = canvas.clientWidth / Math.max(1, canvas.clientHeight)
    const half = Math.max(1.56, 1.74 / wide)
    return {
      tall: Math.min(1, Math.max(0, (1.1 - wide) * 2)),
      x: half * wide,
      y: half,
    }
  }

  const resize = () => {
    const scale = Math.min(devicePixelRatio || 1, 2) * quality
    const width = Math.max(2, Math.round(canvas.clientWidth * scale))
    const height = Math.max(2, Math.round(canvas.clientHeight * scale))
    if (images && canvas.width === width && canvas.height === height) {
      return
    }
    canvas.width = width
    canvas.height = height
    images?.free()
    images = stage(gl, width, height, deep)
  }

  const enter = (to: Pass, wake: number) => {
    const half = view()
    gl.useProgram(to.program)
    gl.uniform1f(to.at("u_time"), time)
    gl.uniform1f(to.at("u_wake"), wake)
    gl.uniform2f(to.at("u_fit"), 1 / half.x, 1 / half.y)
    gl.uniform3f(
      to.at("u_pointer"),
      pointer.x * half.x,
      pointer.y * half.y,
      pointer.live,
    )
    gl.uniform3f(
      to.at("u_turn"),
      START + time * SPIN,
      TILT +
        (TALL_TILT - TILT) * half.tall +
        0.07 * Math.sin(time * 0.21) -
        pointer.y * SWAY * pointer.live,
      0.12 + 0.06 * Math.sin(time * 0.17) + pointer.x * SWAY * pointer.live,
    )
  }

  const screen = (to: Pass, from: Target, into: Target | null) => {
    gl.bindFramebuffer(gl.FRAMEBUFFER, into?.buffer ?? null)
    gl.viewport(
      0,
      0,
      into?.width ?? canvas.width,
      into?.height ?? canvas.height,
    )
    gl.useProgram(to.program)
    gl.activeTexture(gl.TEXTURE0)
    gl.bindTexture(gl.TEXTURE_2D, from.texture)
    gl.uniform1i(to.at("u_image"), 0)
    gl.uniform2f(to.at("u_texel"), 1 / from.width, 1 / from.height)
  }

  /** The nebula sits far behind the band, so the pointer moves it less. */
  const drift = () =>
    [
      pointer.x * pointer.live * 0.035 + time * 0.0016,
      pointer.y * pointer.live * 0.025,
    ] as const

  const paintClouds = (into: Target) => {
    gl.bindFramebuffer(gl.FRAMEBUFFER, into.buffer)
    gl.viewport(0, 0, into.width, into.height)
    gl.useProgram(nebula.program)
    gl.uniform1f(nebula.at("u_time"), time)
    gl.uniform1f(nebula.at("u_aspect"), into.width / into.height)
    gl.uniform2f(nebula.at("u_drift"), ...drift())
    gl.drawArrays(gl.TRIANGLES, 0, 3)
  }

  const printClouds = (from: Target, wake: number) => {
    gl.useProgram(print.program)
    gl.activeTexture(gl.TEXTURE0)
    gl.bindTexture(gl.TEXTURE_2D, from.texture)
    gl.uniform1i(print.at("u_image"), 0)
    gl.uniform1f(print.at("u_time"), time)
    gl.uniform1f(print.at("u_wake"), wake)
    gl.uniform1f(
      print.at("u_cell"),
      Math.max(1, Math.round((canvas.width / canvas.clientWidth) * 1.5)),
    )
    gl.uniform2f(print.at("u_screen"), canvas.width, canvas.height)
    gl.uniform2f(print.at("u_drift"), ...drift())
    gl.drawArrays(gl.TRIANGLES, 0, 3)
  }

  const draw = () => {
    if (!images) {
      return
    }
    const { clouds, levels, scene, smooth } = images
    gl.bindVertexArray(empty)
    gl.disable(gl.BLEND)
    gl.disable(gl.DEPTH_TEST)
    if (drawn % CLOUD_FRAMES === 0 || !running()) {
      paintClouds(clouds)
    }
    drawn += 1
    const eased = Math.min(1, time / WAKE)
    const wake = 1 - (1 - eased) ** 3

    gl.bindFramebuffer(gl.FRAMEBUFFER, smooth)
    gl.viewport(0, 0, canvas.width, canvas.height)
    gl.clearColor(0, 0, 0, 1)
    gl.depthMask(true)
    gl.clear(gl.COLOR_BUFFER_BIT)
    gl.clear(gl.DEPTH_BUFFER_BIT)
    printClouds(clouds, wake)
    gl.enable(gl.DEPTH_TEST)

    enter(skin, wake)
    gl.bindVertexArray(mesh.vao)
    gl.drawElements(gl.TRIANGLES, mesh.count, gl.UNSIGNED_INT, 0)

    gl.bindVertexArray(empty)
    gl.enable(gl.BLEND)
    gl.blendFunc(gl.ONE, gl.ONE)
    gl.depthMask(false)
    enter(thread, wake)
    gl.uniform1f(thread.at("u_threads"), THREADS)
    gl.uniform1f(thread.at("u_segments"), SEGMENTS)
    gl.uniform2f(thread.at("u_screen"), canvas.width, canvas.height)
    gl.drawArraysInstanced(gl.LINE_STRIP, 0, SEGMENTS + 1, THREADS)

    enter(mote, wake)
    gl.uniform1f(
      mote.at("u_pixel"),
      Math.min(canvas.width * 0.8, canvas.height) / 620,
    )
    gl.drawArrays(gl.POINTS, 0, MOTES)

    gl.disable(gl.DEPTH_TEST)
    gl.disable(gl.BLEND)
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, smooth)
    gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, scene.buffer)
    gl.blitFramebuffer(
      0,
      0,
      scene.width,
      scene.height,
      0,
      0,
      scene.width,
      scene.height,
      gl.COLOR_BUFFER_BIT,
      gl.NEAREST,
    )

    let from = scene
    for (const level of levels) {
      screen(down, from, level)
      gl.uniform1f(down.at("u_first"), from === scene ? 1 : 0)
      gl.drawArrays(gl.TRIANGLES, 0, 3)
      from = level
    }
    gl.enable(gl.BLEND)
    for (let i = levels.length - 2; i >= 0; i -= 1) {
      const into = levels[i]
      if (into) {
        screen(up, from, into)
        gl.drawArrays(gl.TRIANGLES, 0, 3)
        from = into
      }
    }
    gl.disable(gl.BLEND)
    screen(finish, scene, null)
    gl.activeTexture(gl.TEXTURE1)
    gl.bindTexture(gl.TEXTURE_2D, from.texture)
    gl.uniform1i(finish.at("u_bloom"), 1)
    gl.drawArrays(gl.TRIANGLES, 0, 3)

    if (!ready) {
      ready = true
      onReady()
    }
  }

  /** Drops the resolution a step when frames keep arriving late. */
  const pace = (dt: number) => {
    slow = dt > 0.024 ? slow + 1 : Math.max(0, slow - 2)
    if (slow > 60 && quality > 0.7) {
      quality = Math.max(0.7, quality * 0.85)
      slow = 0
      resize()
    }
  }

  const tick = (now: number) => {
    const dt = last ? Math.min((now - last) / 1000, 0.1) : 0
    last = now
    time += dt
    pace(dt)
    const k = 1 - Math.exp(-3.2 * dt)
    pointer.x += (pointer.tx - pointer.x) * k
    pointer.y += (pointer.ty - pointer.y) * k
    pointer.live += (pointer.force - pointer.live) * (1 - Math.exp(-1.8 * dt))
    draw()
    frame = running() ? requestAnimationFrame(tick) : 0
  }

  const wake = () => {
    if (reduce.matches) {
      time = STILL
      draw()
    } else if (!frame && running()) {
      last = 0
      frame = requestAnimationFrame(tick)
    }
  }

  const onMove = (event: PointerEvent) => {
    pointer.tx = (event.clientX / innerWidth) * 2 - 1
    pointer.ty = 1 - (event.clientY / innerHeight) * 2
    if (pointer.force === 0 && pointer.live < 0.05) {
      pointer.x = pointer.tx
      pointer.y = pointer.ty
    }
    pointer.force = 1
  }
  const onLeave = () => {
    pointer.force = 0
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
  document.documentElement.addEventListener("pointerleave", onLeave)
  reduce.addEventListener("change", wake)
  addEventListener("pointermove", onMove, { passive: true })
  addEventListener("pointerup", onLift, { passive: true })
  addEventListener("pointercancel", onLeave, { passive: true })
  canvas.addEventListener("webglcontextlost", onLost)
  wake()

  return () => {
    cancelAnimationFrame(frame)
    sizes.disconnect()
    document.removeEventListener("visibilitychange", wake)
    document.documentElement.removeEventListener("pointerleave", onLeave)
    reduce.removeEventListener("change", wake)
    removeEventListener("pointermove", onMove)
    removeEventListener("pointerup", onLift)
    removeEventListener("pointercancel", onLeave)
    canvas.removeEventListener("webglcontextlost", onLost)
    images?.free()
  }
}

/** Starts the band on `canvas`; the returned function stops it. Without WebGL2 the page stays black. */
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
    mote: link(gl, MOTE_VERTEX, MOTE_FRAGMENT),
    nebula: link(gl, SCREEN_VERTEX, NEBULA_FRAGMENT),
    print: link(gl, SCREEN_VERTEX, PRINT_FRAGMENT),
    skin: link(gl, SKIN_VERTEX, SKIN_FRAGMENT),
    thread: link(gl, THREAD_VERTEX, THREAD_FRAGMENT),
    up: link(gl, SCREEN_VERTEX, UP_FRAGMENT),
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
