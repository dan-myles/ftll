// The four pixel letters from the app wordmark, without the wake.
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
