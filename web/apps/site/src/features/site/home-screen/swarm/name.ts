/*
 * The wordmark's letters, 30 pixels by 9, and where they stand on the screen.
 * The print fills them with chrome; the swarm lands on them first.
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

/** Each row as bits, the first pixel highest. */
export const NAME_BITS = ROWS.map((row) =>
  Number.parseInt(row.replaceAll("#", "1").replaceAll(".", "0"), 2),
).join(", ")

const LIT = ROWS.flatMap((row, y) =>
  [...row.matchAll(/#/gu)].map(({ index }) => `vec2(${index}, ${y})`),
)

export const LIT_COUNT = LIT.length
export const LIT_PIXELS = LIT.join(", ")

/** One letter pixel is a whole number of grains. `size` is the screen, in grains. */
export const NAME_PLACE = `
float name_unit(vec2 size) {
  return max(2., floor(min(size.x * 0.64 / 30., size.y * 0.32 / 9.)));
}
vec2 name_corner(vec2 size, float unit) {
  return floor((size - vec2(30., 9.) * unit) * 0.5) + vec2(0., floor(size.y * 0.02));
}
`
