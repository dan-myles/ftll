/** A text the query was found in, with where its letters landed and how well. */
export interface Match {
  /** Lower is better: letters close together and at word starts score low. */
  score: number
  /** The offsets of the matched letters, for highlighting. */
  hits: number[]
}

/**
 * Finds the query's letters in order inside the text, the way a palette
 * narrows as you type: `ar` finds `archive`, `sok` finds `Sam Okafor`.
 *
 * @remarks
 * Letters are matched without case. Each gap between matched letters costs
 * one, except a gap that lands on the start of a word, which is free, so
 * initials and prefixes come first. An empty query matches everything at
 * zero.
 */
export function fuzzy(query: string, text: string): Match | undefined {
  const needle = query.toLowerCase()
  const hay = text.toLowerCase()
  const hits: number[] = []
  let score = 0
  let from = 0

  for (const letter of needle) {
    if (letter === " ") {
      continue
    }
    const at = hay.indexOf(letter, from)
    if (at === -1) {
      return undefined
    }
    const start = at === 0 || hay[at - 1] === " "
    score += start ? 0 : at - from
    hits.push(at)
    from = at + 1
  }
  return { score, hits }
}

/** Items in order of their score, lowest first, leaving the given array as it was. */
export function order<T>(items: T[], score: (item: T) => number) {
  const sorted = [...items]
  sorted.sort((a, b) => score(a) - score(b))
  return sorted
}

/** The text cut into runs, each marked whether the query hit it. */
export function runs(text: string, hits: number[]) {
  const set = new Set(hits)
  const parts: { start: number; text: string; hit: boolean }[] = []
  for (const [index, letter] of [...text].entries()) {
    const hit = set.has(index)
    const last = parts.at(-1)
    if (last && last.hit === hit) {
      last.text += letter
      continue
    }
    parts.push({ start: index, text: letter, hit })
  }
  return parts
}
