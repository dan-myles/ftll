/*
 * What the swarm is doing. It arrives, settles into the attractor, spells the
 * name, lets it go, takes off again, and settles once more. Every value is
 * continuous, and the flight itself never repeats, so there is no seam.
 */

/** Seconds from one landing to the next. */
const ROUND = 37
/** Seconds of flight before the first landing begins. */
const ARRIVAL = 2.2
/** Seconds after a landing begins that the name starts to come, and to go, and how slowly. */
const NAME = { comes: 11, drift: 3.4, goes: 21 } as const
/** Seconds after a landing begins that the swarm takes off again. */
const LEAVES = 26.5

const ramp = (x: number) => {
  const t = Math.min(1, Math.max(0, x))
  return t * t * (3 - 2 * t)
}

export interface Moment {
  /** Seconds since the swarm began to land. Negative while it is still arriving. */
  landing: number
  /** Seconds since it began to take off again. Negative before that. */
  leaving: number
  /** How much of the name has been called up, 0 to 1. */
  name: number
}

/** What is happening `time` seconds in. */
export const momentAt = (time: number): Moment => {
  const since = time - ARRIVAL
  const landing = since < 0 ? since : since % ROUND
  return {
    landing,
    leaving: landing - LEAVES,
    name:
      ramp((landing - NAME.comes) / NAME.drift) *
      ramp((NAME.goes + NAME.drift - landing) / NAME.drift),
  }
}
