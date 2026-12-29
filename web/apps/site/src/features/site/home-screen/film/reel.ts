/*
 * The film's running order: eight visions, each carried into the next on the
 * same smoke, at the pace of slow breathing. The name drifts through it.
 */

interface Part {
  /** Where the camera leans: x and y, with the frame's half height as 1. */
  focus: readonly [number, number]
  /** The vision's number in the shader. */
  scene: number
  seconds: number
}

const DAWN: Part = { focus: [-0.13, 0.28], scene: 0, seconds: 6 }
const ECLIPSE: Part = { focus: [0, 0.215], scene: 1, seconds: 5 }
const HALL: Part = { focus: [0, -0.05], scene: 2, seconds: 4.8 }
const TRAILS: Part = { focus: [0, 0.2], scene: 3, seconds: 4.8 }
/** The attractor's scene, which is also drawn with points. */
export const SWARM = 4
const ATTRACTOR: Part = { focus: [0, 0.04], scene: SWARM, seconds: 8 }
const CITY: Part = { focus: [-0.42, 0.34], scene: 5, seconds: 4.8 }
const ORBS: Part = { focus: [0, 0.2], scene: 6, seconds: 4.8 }
const FLOWER: Part = { focus: [0, 0], scene: 7, seconds: 4.8 }

const PARTS = [
  DAWN,
  ECLIPSE,
  HALL,
  ORBS,
  FLOWER,
  CITY,
  TRAILS,
  ATTRACTOR,
] as const

/** When the name drifts in and when it is gone, in seconds. */
const NAMES = [
  [1.2, 6.4],
  [18, 23.2],
  [37, 42.6],
] as const

export const LENGTH = PARTS.reduce((sum, part) => sum + part.seconds, 0)

/** Seconds one vision takes to become the next. */
const MELT = 2.6
/** Seconds the name takes to come, and to go. */
const DRIFT = 1.7

const ramp = (from: number, to: number, at: number) => {
  const x = Math.min(1, Math.max(0, (at - from) / (to - from)))
  return x * x * (3 - 2 * x)
}

export interface Frame {
  focus: readonly [number, number]
  /** The last vision's focus, which it goes on leaning toward. */
  from: readonly [number, number]
  /** How much of the name is there, 0 to 1. */
  name: number
  /** How far through its own run the vision is, 0 to 1. */
  part: number
  scene: number
  /** How much of the last vision this one has replaced, 0 to 1. */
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
      ([up, down]) => ramp(up, up + DRIFT, now) * ramp(down, down - DRIFT, now),
    ),
  )
  const take = ramp(0, MELT, at)
  return {
    focus,
    from: before.focus,
    name,
    part: at / seconds,
    scene,
    take,
  }
}
