/*
 * The film's running order. It has no beginning to come back to: after the
 * first eight visions they return in a new order each time, sometimes seen
 * mirrored, and the name keeps a rhythm of its own that never lines up.
 */

interface Vision {
  /** Where the camera leans: x and y, with the frame's half height as 1. */
  focus: readonly [number, number]
  /** The vision's number in the shader. */
  scene: number
}

/** The attractor's scene, which is also drawn with points. */
export const SWARM = 4

const VISIONS: readonly Vision[] = [
  { focus: [-0.13, 0.28], scene: 0 },
  { focus: [0, 0.215], scene: 1 },
  { focus: [0, -0.05], scene: 2 },
  { focus: [0, 0.2], scene: 6 },
  { focus: [0, 0], scene: 7 },
  { focus: [-0.42, 0.34], scene: 5 },
  { focus: [0, 0.2], scene: 3 },
  { focus: [0, 0.04], scene: SWARM },
]

/** Seconds from one vision's arrival to the next one's. */
export const EVERY = 7.6
/** Seconds two visions share the screen while one becomes the other. */
const MELT = 5.2
/** The name: when it first comes, how long it stays, how often, and how slowly it comes and goes. */
const NAME = { drift: 2.6, every: 20.9, first: 1.4, stay: 8.2 } as const

const ease = (x: number) => {
  const t = Math.min(1, Math.max(0, x))
  return t * t * t * (t * (t * 6 - 15) + 10)
}

/** A number from 0 to 1 that is always the same for the same `seed`. */
const chance = (seed: number) => {
  const x = Math.sin(seed * 127.1 + 11.7) * 43_758.5453
  return x - Math.floor(x)
}

const shuffle = (index: number) =>
  VISIONS.map((vision, i) => ({ at: chance(index * 31 + i), vision }))
    // oxlint-disable-next-line unicorn/no-array-sort -- `map` just made this array, and the site's `lib` has no `toSorted`
    .sort((a, b) => a.at - b.at)
    .map(({ vision }) => vision)

/** The rounds so far, so a page left open for days never works them out again. */
const rounds: (readonly Vision[])[] = [VISIONS]

/** The order of one round of visions. The first is as written. */
const round = (index: number) => {
  for (let i = rounds.length; i <= index; i += 1) {
    const order = shuffle(i)
    // Never the same vision twice running, across the seam between rounds.
    if (order[0] === rounds[i - 1]?.at(-1)) {
      order.reverse()
    }
    rounds.push(order)
  }
  return rounds[index] ?? VISIONS
}

export interface Shot extends Vision {
  /** -1 when the vision is seen mirrored. */
  flip: number
  /** How far through its time on screen the vision is, 0 to 1. */
  part: number
}

const shotAt = (index: number, time: number): Shot => {
  const lap = Math.floor(index / VISIONS.length)
  const vision = round(lap)[index % VISIONS.length] ?? {
    focus: [0, 0],
    scene: 0,
  }
  return {
    ...vision,
    flip: lap > 0 && chance(index + 0.5) > 0.5 ? -1 : 1,
    part: Math.min(1, (time - index * EVERY) / (EVERY + MELT)),
  }
}

export interface Frame {
  /** The vision that is leaving, while there is one. */
  from: Shot | null
  /** How much of the name is there, 0 to 1. */
  name: number
  /** How far `from` has become `to`, 0 to 1. */
  take: number
  to: Shot
}

/** What is on screen `time` seconds in. */
export const frameAt = (time: number): Frame => {
  const index = Math.floor(time / EVERY)
  const since = time - index * EVERY
  const melting = index > 0 && since < MELT
  const beat = (time - NAME.first) % NAME.every
  return {
    from: melting ? shotAt(index - 1, time) : null,
    name:
      time < NAME.first
        ? 0
        : ease(beat / NAME.drift) * ease((NAME.stay - beat) / NAME.drift),
    take: melting ? ease(since / MELT) : 1,
    to: shotAt(index, time),
  }
}
