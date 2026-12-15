/*
 * The Möbius band the landing page draws, in one place for both renderers:
 * the still frame the server renders as SVG, and the WebGL renderer the
 * browser loads afterwards. They share the surface, the pose and the
 * projection, so the live drawing takes over from the still one without a
 * jump.
 *
 * The band is parameterised by u (around the loop, 0 to 2π) and v (across
 * the band, -1 to 1). Going once around turns the band over: the point at
 * (u + 2π, v) is the point at (u, -v). That is why a line along the band at
 * v closes only after two turns, and why the band has one edge.
 */

/** The radius of the loop's centre line. */
const RADIUS = 1
/** Half the band's width, as a fraction of the radius. */
const HALF_WIDTH = 0.44
/** How far the camera sits from the band's centre. */
const DISTANCE = 4.6
/** The lens: the projected size of a unit at the band's centre. */
const FOCAL = 3.3
/** The band leans back so the loop reads as a loop and the twist shows. */
const TILT = -1.12
/** A slight roll, so the pose is never square to the frame. */
const ROLL = 0.18
/** The still frame's turn about the band's axis. */
export const REST_SPIN = 2.25

/** Lines along the band, as v from the centre line out to the edge. */
export const STRANDS = [0, 0.25, 0.5, 0.75, 1] as const
/** Rows of dots across the band, and dots per row. */
export const ROWS = 84
export const DOTS = 11

export interface Pose {
  /** The band's turn about its own axis, in radians. */
  spin: number
  /** Extra lean from the pointer, in radians. */
  pitch: number
  yaw: number
}

export const restPose: Pose = { pitch: 0, spin: REST_SPIN, yaw: 0 }

/** A projected point: x and y in units of the band's radius, y down. */
export interface Projected {
  x: number
  y: number
  /** 0 at the back of the band, 1 at the front. */
  depth: number
}

/** The constants the WebGL shader needs to project exactly as `project` does. */
export const lens = {
  distance: DISTANCE,
  focal: FOCAL,
  halfWidth: HALF_WIDTH,
  radius: RADIUS,
  roll: ROLL,
  tilt: TILT,
} as const

/** The band's surface at (u, v), before any pose. */
const surface = (u: number, v: number): [number, number, number] => {
  const r = RADIUS + v * HALF_WIDTH * Math.cos(u / 2)
  return [r * Math.cos(u), r * Math.sin(u), v * HALF_WIDTH * Math.sin(u / 2)]
}

/** The band's point at (u, v), posed and projected. */
export const project = (u: number, v: number, pose: Pose): Projected => {
  const [x0, y0, z0] = surface(u, v)
  // Spin about the band's own axis (z).
  const cs = Math.cos(pose.spin)
  const ss = Math.sin(pose.spin)
  const x1 = x0 * cs - y0 * ss
  const y1 = x0 * ss + y0 * cs
  // Lean back about x, with the pointer's pitch.
  const tilt = TILT + pose.pitch
  const ct = Math.cos(tilt)
  const st = Math.sin(tilt)
  const y2 = y1 * ct - z0 * st
  const z2 = y1 * st + z0 * ct
  // Roll and the pointer's yaw about the view axis and y.
  const yaw = ROLL + pose.yaw
  const cy = Math.cos(yaw)
  const sy = Math.sin(yaw)
  const x3 = x1 * cy + z2 * sy
  const z3 = -x1 * sy + z2 * cy
  const scale = FOCAL / (DISTANCE - z3)
  return {
    depth: Math.min(1, Math.max(0, (z3 + 1.3) / 2.6)),
    x: x3 * scale,
    y: -y2 * scale,
  }
}

/** Samples along a strand: one turn for the centre line, two for the rest. */
export const strandTurns = (v: number) => (v === 0 ? 1 : 2)
