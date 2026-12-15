/*
 * FTLL's wordmark: the app's four pixel letters with 2-pixel strokes, from
 * `ROWS` in native/crates/ftll-design/src/theme/mark.rs (the letters only,
 * without the wake, as the app draws it since v3.1).
 */
const ROWS = [
  "######..######..##......##....",
  "######..######..##......##....",
  "##........##....##......##....",
  "#####.....##....##......##....",
  "#####.....##....##......##....",
  "##........##....##......##....",
  "##........##....##......##....",
  "##........##....######..######",
  "##........##....######..######",
] as const

/** One horizontal run per row of consecutive pixels, as path commands. */
const PATH = ROWS.flatMap((row, y) =>
  [...row.matchAll(/#+/gu)].map(
    (run) => `M${run.index} ${y}h${run[0].length}v1h-${run[0].length}z`,
  ),
).join("")

export function Wordmark({ className }: Readonly<{ className?: string }>) {
  return (
    <svg
      aria-label="FTLL"
      className={className}
      fill="currentColor"
      role="img"
      shapeRendering="crispEdges"
      viewBox="0 0 30 9"
    >
      <path d={PATH} />
    </svg>
  )
}
