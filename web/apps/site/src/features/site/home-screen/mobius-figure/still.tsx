import type { Projected } from "#site/lib/mobius.ts"

import {
  DOTS,
  ROWS,
  STRANDS,
  project,
  restPose,
  strandTurns,
} from "#site/lib/mobius.ts"

/*
 * The band at rest, as SVG the server renders: the first paint, the frame
 * visitors who ask for reduced motion keep, and what a browser without
 * WebGL2 shows. Lines and dots are sorted into depth layers, each one path,
 * so the back of the band recedes without an element per segment.
 */

/** Depth layers, back to front. */
const LAYERS = ["back", "far", "near", "front"] as const
/** Projected units to viewBox units: the band's radius is 100. */
const UNIT = 100
const SAMPLES = 180

const layerOf = (depth: number) =>
  Math.min(LAYERS.length - 1, Math.floor(depth * LAYERS.length))
const at = (p: Projected) =>
  `${(p.x * UNIT).toFixed(1)} ${(p.y * UNIT).toFixed(1)}`

/** Each strand as runs of segments, cut wherever it crosses into another layer. */
const strandPaths = () => {
  const layers = LAYERS.map(() => [] as string[])
  for (const v of STRANDS) {
    const count = SAMPLES * strandTurns(v)
    const step = (2 * Math.PI * strandTurns(v)) / count
    let previous = project(0, v, restPose)
    for (let i = 1; i <= count; i += 1) {
      const next = project(i * step, v, restPose)
      layers[layerOf((previous.depth + next.depth) / 2)]?.push(
        `M${at(previous)}L${at(next)}`,
      )
      previous = next
    }
  }
  return layers.map((segments, layer) => ({
    d: segments.join(""),
    layer,
    name: LAYERS[layer],
  }))
}

/** Each dot as a zero-length line, drawn by its round cap. */
const dotPaths = () => {
  const layers = LAYERS.map(() => [] as string[])
  for (let row = 0; row < ROWS; row += 1) {
    const u = (row / ROWS) * 2 * Math.PI
    for (let dot = 0; dot < DOTS; dot += 1) {
      const p = project(u, (dot / (DOTS - 1)) * 2 - 1, restPose)
      layers[layerOf(p.depth)]?.push(`M${at(p)}h0`)
    }
  }
  return layers.map((points, layer) => ({
    d: points.join(""),
    layer,
    name: LAYERS[layer],
  }))
}

const strands = strandPaths()
const dots = dotPaths()

export function MobiusStill() {
  return (
    <svg
      aria-hidden="true"
      className="mobius-still"
      fill="none"
      preserveAspectRatio="xMidYMid meet"
      stroke="currentColor"
      strokeLinecap="round"
      viewBox="-125 -125 250 250"
    >
      {strands.map(({ d, layer, name }) => (
        <path
          d={d}
          key={`strand-${name}`}
          opacity={0.14 + layer * 0.16}
          strokeWidth={0.35}
          vectorEffect="non-scaling-stroke"
        />
      ))}
      {dots.map(({ d, layer, name }) => (
        <path
          d={d}
          key={`dot-${name}`}
          opacity={0.25 + layer * 0.22}
          strokeWidth={0.9 + layer * 0.35}
        />
      ))}
    </svg>
  )
}
