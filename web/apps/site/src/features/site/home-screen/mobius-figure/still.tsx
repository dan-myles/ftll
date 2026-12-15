import type { Projected } from "#site/lib/mobius.ts"

import {
  DOTS,
  EDGE_SAMPLES,
  ROWS,
  dotV,
  edgeU,
  project,
  restPose,
  rowU,
} from "#site/lib/mobius.ts"

/*
 * The band at rest, as SVG the server renders: the first paint, the frame
 * visitors who ask for reduced motion keep, and what a browser without
 * WebGL2 shows. It draws what the live band draws: the one edge as a
 * continuous line, rulings across the width, and a row of dots on each.
 * Everything is sorted into depth layers of one path each, so the back of
 * the band recedes without an element per segment.
 */

/** Depth layers, back to front. */
const LAYERS = ["back", "far", "near", "front"] as const
/** Projected units to viewBox units: the band's radius is 100. */
const UNIT = 100

const layerOf = (depth: number) =>
  Math.min(LAYERS.length - 1, Math.floor(depth * LAYERS.length))
const at = (p: Projected) =>
  `${(p.x * UNIT).toFixed(1)} ${(p.y * UNIT).toFixed(1)}`

/** Path data per layer, from a list of (depth, commands) pieces. */
const layered = (pieces: [number, string][]) => {
  const layers = LAYERS.map(() => [] as string[])
  for (const [depth, commands] of pieces) {
    layers[layerOf(depth)]?.push(commands)
  }
  return layers.map((commands, layer) => ({
    d: commands.join(""),
    layer,
    name: LAYERS[layer],
  }))
}

/** A straight piece from a to b, in the layer of its midpoint. */
const segment = (a: Projected, b: Projected): [number, string] => [
  (a.depth + b.depth) / 2,
  `M${at(a)}L${at(b)}`,
]

/** The edge, followed around twice, segment by segment. */
const edge = layered(
  Array.from({ length: EDGE_SAMPLES }, (_, i) =>
    segment(project(edgeU(i), 1, restPose), project(edgeU(i + 1), 1, restPose)),
  ),
)

/** Each ruling from one side of the band to the other. */
const rulings = layered(
  Array.from({ length: ROWS }, (_, row) =>
    segment(project(rowU(row), -1, restPose), project(rowU(row), 1, restPose)),
  ),
)

/** Each dot as a zero-length line, drawn by its round cap. */
const dots = layered(
  Array.from({ length: ROWS * DOTS }, (_, i): [number, string] => {
    const p = project(rowU(Math.floor(i / DOTS)), dotV(i % DOTS), restPose)
    return [p.depth, `M${at(p)}h0`]
  }),
)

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
      {rulings.map(({ d, layer, name }) => (
        <path
          d={d}
          key={`ruling-${name}`}
          opacity={0.12 + layer * 0.12}
          strokeWidth={0.5}
          vectorEffect="non-scaling-stroke"
        />
      ))}
      {edge.map(({ d, layer, name }) => (
        <path
          d={d}
          key={`edge-${name}`}
          opacity={0.35 + layer * 0.2}
          strokeWidth={1}
          vectorEffect="non-scaling-stroke"
        />
      ))}
      {dots.map(({ d, layer, name }) => (
        <path
          d={d}
          key={`dot-${name}`}
          opacity={0.25 + layer * 0.22}
          strokeWidth={1.1 + layer * 0.4}
        />
      ))}
    </svg>
  )
}
