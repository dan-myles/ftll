/*
 * The film's running order: nine visions, every one found in the heart of the
 * one before. They come faster and faster, like a pulse, until they fall into
 * the attractor, which holds; and the name burns out of it.
 */

interface Part {
  /** Where the camera leans, and where the next vision opens: x and y, with the frame's half height as 1. */
  focus: readonly [number, number]
  /** The vision's number in the shader. */
  scene: number
  seconds: number
}

const DAWN: Part = { focus: [-0.13, 0.28], scene: 0, seconds: 1.7 }
const ECLIPSE: Part = { focus: [0, 0.215], scene: 1, seconds: 1.4 }
const HALL: Part = { focus: [0, -0.05], scene: 2, seconds: 1.3 }
const TRAILS: Part = { focus: [0, 0.2], scene: 3, seconds: 1 }
/** The attractor's scene, which is also drawn with points. */
export const SWARM = 4
const ATTRACTOR: Part = { focus: [0, 0.04], scene: SWARM, seconds: 3.6 }
const CITY: Part = { focus: [-0.42, 0.34], scene: 5, seconds: 1 }
const ORBS: Part = { focus: [0, 0.2], scene: 6, seconds: 1.25 }
const THROAT: Part = { focus: [0, 0], scene: 7, seconds: 1.1 }
const WINDOWS: Part = { focus: [0, 0], scene: 8, seconds: 1.25 }

const PARTS = [
  DAWN,
  ECLIPSE,
  HALL,
  ORBS,
  THROAT,
  WINDOWS,
  CITY,
  TRAILS,
  ATTRACTOR,
] as const

/** When the name burns in and when it is gone, in seconds. */
const NAMES = [
  [0.3, 2.3],
  [5, 6.7],
  [11.5, 13.45],
] as const

export const LENGTH = PARTS.reduce((sum, part) => sum + part.seconds, 0)

/** Seconds it takes to fall from one vision into the next. */
const FALL = 0.6
/** Seconds the name takes to burn in, and out. */
const BURN = 0.4

const ramp = (from: number, to: number, at: number) => {
  const x = Math.min(1, Math.max(0, (at - from) / (to - from)))
  return x * x * (3 - 2 * x)
}

export interface Frame {
  focus: readonly [number, number]
  /** The last vision's focus: where this one opens. */
  from: readonly [number, number]
  /** How much of the name is there, 0 to 1. */
  name: number
  /** How far through its own run the vision is, 0 to 1. */
  part: number
  scene: number
  /** How badly the picture is slipping. */
  shake: number
  /** How far the fall into this vision has got, 0 to 1. */
  take: number
}

const wrap = (time: number) => ((time % LENGTH) + LENGTH) % LENGTH

const place = (time: number) => {
  let at = wrap(time)
  let index = 0
  while (index < PARTS.length - 1 && at >= (PARTS[index] ?? DAWN).seconds) {
    at -= (PARTS[index] ?? DAWN).seconds
    index += 1
  }
  return { at, index }
}

/** The moment the vision after this one opens. */
export const nextFrom = (time: number) => {
  const { at, index } = place(time)
  return time - at + (PARTS[index] ?? DAWN).seconds
}

/** What is on screen `time` seconds in. */
export const frameAt = (time: number): Frame => {
  const { at, index } = place(time)
  const { focus, scene, seconds } = PARTS[index] ?? DAWN
  const before = PARTS[(index + PARTS.length - 1) % PARTS.length] ?? DAWN
  const now = wrap(time)
  const name = Math.max(
    ...NAMES.map(
      ([up, down]) => ramp(up, up + BURN, now) * ramp(down, down - BURN, now),
    ),
  )
  const take = Math.min(1, at / FALL)
  return {
    focus,
    from: before.focus,
    name,
    part: at / seconds,
    scene,
    shake:
      0.8 * Math.sin(Math.PI * take) ** 2 + 0.7 * Math.sin(Math.PI * name) ** 2,
    take,
  }
}
