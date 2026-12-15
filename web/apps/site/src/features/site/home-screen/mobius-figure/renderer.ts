import {
  DOTS,
  EDGE_SAMPLES,
  REST_SPIN,
  ROWS,
  dotV,
  edgeU,
  lens,
  rowU,
} from "#site/lib/mobius.ts"

/*
 * The live band, in raw WebGL2: its one edge as a continuous line, and
 * hairline rulings across its width, each with a row of dots, flowing
 * around the loop while the band turns. The vertex shader projects
 * exactly as `project` in lib/mobius.ts does, so the first frame lands on
 * the server's still one. The loop runs only while the figure is on screen
 * and the tab is visible, and stops for good when the visitor asks for
 * reduced motion.
 */

const VERTEX = `#version 300 es
in vec2 a_uv;
uniform float u_spin, u_pitch, u_yaw, u_flow;
uniform vec2 u_scale;
uniform float u_point;
out float v_depth;

const float RADIUS = ${lens.radius.toFixed(4)};
const float HALF_WIDTH = ${lens.halfWidth.toFixed(4)};
const float DISTANCE = ${lens.distance.toFixed(4)};
const float FOCAL = ${lens.focal.toFixed(4)};
const float TILT = ${lens.tilt.toFixed(4)};
const float ROLL = ${lens.roll.toFixed(4)};

void main() {
  float u = a_uv.x + u_flow;
  float v = a_uv.y;
  float r = RADIUS + v * HALF_WIDTH * cos(u * 0.5);
  vec3 p = vec3(r * cos(u), r * sin(u), v * HALF_WIDTH * sin(u * 0.5));
  float cs = cos(u_spin), ss = sin(u_spin);
  vec2 xy = vec2(p.x * cs - p.y * ss, p.x * ss + p.y * cs);
  float tilt = TILT + u_pitch;
  float ct = cos(tilt), st = sin(tilt);
  float y2 = xy.y * ct - p.z * st;
  float z2 = xy.y * st + p.z * ct;
  float yaw = ROLL + u_yaw;
  float cy = cos(yaw), sy = sin(yaw);
  float x3 = xy.x * cy + z2 * sy;
  float z3 = -xy.x * sy + z2 * cy;
  float scale = FOCAL / (DISTANCE - z3);
  v_depth = clamp((z3 + 1.3) / 2.6, 0.0, 1.0);
  gl_Position = vec4(x3 * scale * u_scale.x, y2 * scale * u_scale.y, 0.0, 1.0);
  gl_PointSize = u_point * (0.9 + v_depth * 1.4);
}`

const FRAGMENT = `#version 300 es
precision mediump float;
in float v_depth;
uniform vec3 u_color;
uniform vec2 u_alpha;
uniform bool u_round;
out vec4 color;

void main() {
  float a = u_alpha.x + u_alpha.y * v_depth;
  if (u_round) {
    float d = length(gl_PointCoord - 0.5);
    a *= 1.0 - smoothstep(0.38, 0.5, d);
  }
  color = vec4(u_color * a, a);
}`

/** Radians per second: the band's turn, and the dots' travel around it. */
const SPIN_SPEED = 0.11
const FLOW_SPEED = 0.16
/** How far the pointer leans the band, in radians, and how fast it follows. */
const LEAN = 0.14
const FOLLOW = 4
/** Projected units across the drawing's shorter side, as the still's viewBox. */
const SPAN = 2.5
/** The edge, as one line strip around both turns. */
const edgeVertices = () =>
  Array.from({ length: EDGE_SAMPLES + 1 }, (_, i) => [edgeU(i), 1]).flat()

/** The rulings, as line pairs from one side of the band to the other. */
const rulingVertices = () =>
  Array.from({ length: ROWS }, (_, row) => [rowU(row), -1, rowU(row), 1]).flat()

/** A row of dots on each ruling. */
const dotVertices = () =>
  Array.from({ length: ROWS * DOTS }, (_, i) => [
    rowU(Math.floor(i / DOTS)),
    dotV(i % DOTS),
  ]).flat()

const compile = (gl: WebGL2RenderingContext, type: number, source: string) => {
  const shader = gl.createShader(type)
  if (shader) {
    gl.shaderSource(shader, source)
    gl.compileShader(shader)
  }
  return shader
}

/**
 * Compiles and links the program without asking whether it worked: the
 * first status query waits for the driver, so `mount` asks only once
 * `KHR_parallel_shader_compile` says the work is done.
 */
const link = (gl: WebGL2RenderingContext) => {
  const vertex = compile(gl, gl.VERTEX_SHADER, VERTEX)
  const fragment = compile(gl, gl.FRAGMENT_SHADER, FRAGMENT)
  if (!(vertex && fragment)) {
    return null
  }
  const program = gl.createProgram()
  gl.attachShader(program, vertex)
  gl.attachShader(program, fragment)
  gl.linkProgram(program)
  return program
}

/** A vertex array over `data`, as (u, v) pairs. */
const upload = (
  gl: WebGL2RenderingContext,
  program: WebGLProgram,
  data: number[],
) => {
  const vao = gl.createVertexArray()
  gl.bindVertexArray(vao)
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer())
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(data), gl.STATIC_DRAW)
  const at = gl.getAttribLocation(program, "a_uv")
  gl.enableVertexAttribArray(at)
  gl.vertexAttribPointer(at, 2, gl.FLOAT, false, 0, 0)
  gl.bindVertexArray(null)
  return { count: data.length / 2, vao }
}

/** The ink the figure is drawn in, from its CSS `color`, as sRGB channels from 0 to 1. */
const inkOf = (element: Element): [number, number, number] => {
  const channels = getComputedStyle(element).color.match(/[\d.]+/gu) ?? []
  const [r = 0, g = 0, b = 0] = channels.map(Number)
  return [r / 255, g / 255, b / 255]
}

interface Options {
  /** Called once the first frame is on the canvas. */
  onReady: () => void
  /** Called when the drawing can't go on, such as a lost context. */
  onLost: () => void
}

/** Draws the band with a linked program until the returned function stops it. */
const run = (
  canvas: HTMLCanvasElement,
  gl: WebGL2RenderingContext,
  program: WebGLProgram,
  options: Options,
) => {
  const edge = upload(gl, program, edgeVertices())
  const rulings = upload(gl, program, rulingVertices())
  const dots = upload(gl, program, dotVertices())
  const uniform = (name: string) => gl.getUniformLocation(program, name)
  const u = {
    alpha: uniform("u_alpha"),
    color: uniform("u_color"),
    flow: uniform("u_flow"),
    pitch: uniform("u_pitch"),
    point: uniform("u_point"),
    round: uniform("u_round"),
    scale: uniform("u_scale"),
    spin: uniform("u_spin"),
    yaw: uniform("u_yaw"),
  }

  const reduce = matchMedia("(prefers-reduced-motion: reduce)")
  const scheme = matchMedia("(prefers-color-scheme: dark)")
  let ink = inkOf(canvas)
  let dpr = 1
  let elapsed = 0
  let last = 0
  let frame = 0
  let visible = true
  let ready = false
  const lean = { pitch: 0, targetPitch: 0, targetYaw: 0, yaw: 0 }

  const resize = () => {
    dpr = Math.min(devicePixelRatio || 1, 2)
    const width = Math.round(canvas.clientWidth * dpr)
    const height = Math.round(canvas.clientHeight * dpr)
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width
      canvas.height = height
    }
    gl.viewport(0, 0, width, height)
  }

  const draw = () => {
    const { width, height } = canvas
    const unit = Math.min(width, height) / SPAN
    gl.clearColor(0, 0, 0, 0)
    gl.clear(gl.COLOR_BUFFER_BIT)
    gl.useProgram(program)
    gl.enable(gl.BLEND)
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA)
    gl.uniform1f(u.spin, REST_SPIN + elapsed * SPIN_SPEED)
    gl.uniform1f(u.pitch, lean.pitch)
    gl.uniform1f(u.yaw, lean.yaw)
    gl.uniform2f(u.scale, (2 * unit) / width, (2 * unit) / height)
    gl.uniform3f(u.color, ...ink)
    gl.uniform1f(u.point, 2.2 * dpr)

    gl.uniform1i(u.round, 0)
    gl.uniform1f(u.flow, 0)
    gl.uniform2f(u.alpha, 0.3, 0.65)
    gl.bindVertexArray(edge.vao)
    gl.drawArrays(gl.LINE_STRIP, 0, edge.count)

    gl.uniform1f(u.flow, elapsed * FLOW_SPEED)
    gl.uniform2f(u.alpha, 0.08, 0.4)
    gl.bindVertexArray(rulings.vao)
    gl.drawArrays(gl.LINES, 0, rulings.count)

    gl.uniform1i(u.round, 1)
    gl.uniform2f(u.alpha, 0.22, 0.78)
    gl.bindVertexArray(dots.vao)
    gl.drawArrays(gl.POINTS, 0, dots.count)
    gl.bindVertexArray(null)

    if (!ready) {
      ready = true
      options.onReady()
    }
  }

  const running = () => visible && !document.hidden && !reduce.matches

  const tick = (now: number) => {
    const dt = last ? Math.min((now - last) / 1000, 0.1) : 0
    last = now
    elapsed += dt
    // Critically damped follow, so the lean settles without overshoot.
    const k = 1 - Math.exp(-FOLLOW * dt)
    lean.pitch += (lean.targetPitch - lean.pitch) * k
    lean.yaw += (lean.targetYaw - lean.yaw) * k
    draw()
    frame = running() ? requestAnimationFrame(tick) : 0
  }

  const wake = () => {
    if (!frame && running()) {
      last = 0
      frame = requestAnimationFrame(tick)
    }
  }

  const onPointer = (event: PointerEvent) => {
    if (event.pointerType !== "mouse") {
      return
    }
    lean.targetYaw = ((event.clientX / innerWidth) * 2 - 1) * LEAN
    lean.targetPitch = ((event.clientY / innerHeight) * 2 - 1) * LEAN
    wake()
  }

  const onScheme = () => {
    ink = inkOf(canvas)
    draw()
  }

  const onLost = (event: Event) => {
    event.preventDefault()
    cancelAnimationFrame(frame)
    frame = 0
    options.onLost()
  }

  const sizes = new ResizeObserver(() => {
    resize()
    draw()
  })
  const sight = new IntersectionObserver(([entry]) => {
    visible = entry?.isIntersecting ?? true
    wake()
  })

  resize()
  sizes.observe(canvas)
  sight.observe(canvas)
  document.addEventListener("visibilitychange", wake)
  reduce.addEventListener("change", wake)
  scheme.addEventListener("change", onScheme)
  addEventListener("pointermove", onPointer, { passive: true })
  canvas.addEventListener("webglcontextlost", onLost)
  draw()
  wake()

  return () => {
    cancelAnimationFrame(frame)
    sizes.disconnect()
    sight.disconnect()
    document.removeEventListener("visibilitychange", wake)
    reduce.removeEventListener("change", wake)
    scheme.removeEventListener("change", onScheme)
    removeEventListener("pointermove", onPointer)
    canvas.removeEventListener("webglcontextlost", onLost)
  }
}

/**
 * Starts the band on `canvas`, or returns `null` when the browser has no
 * WebGL2, so the still frame stays. The shaders compile in the background
 * where the driver can (`KHR_parallel_shader_compile`), checked once a
 * frame, so setting up never holds the main thread for long. The returned
 * function stops it.
 */
export const mount = (canvas: HTMLCanvasElement, options: Options) => {
  const gl = canvas.getContext("webgl2", {
    alpha: true,
    antialias: true,
    powerPreference: "low-power",
    premultipliedAlpha: true,
  })
  const program = gl && link(gl)
  if (!(gl && program)) {
    return null
  }
  const parallel = gl.getExtension("KHR_parallel_shader_compile")
  let stop: (() => void) | null = null
  let wait = 0
  const ready = () => {
    if (
      parallel &&
      gl.getProgramParameter(program, parallel.COMPLETION_STATUS_KHR) !== true
    ) {
      wait = requestAnimationFrame(ready)
      return
    }
    if (gl.getProgramParameter(program, gl.LINK_STATUS) === true) {
      stop = run(canvas, gl, program, options)
    }
  }
  wait = requestAnimationFrame(ready)
  return () => {
    cancelAnimationFrame(wait)
    stop?.()
  }
}
