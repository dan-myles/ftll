/*
 * Column widths, in cells, shared by every screen that lines things up:
 * the inbox, the palette and the thread. Text starts at column 6; columns
 * 2 to 5 are the gutter, where the cursor bar and the unread dot sit.
 */

/** The left margin before the text column. */
export const margin = 6

/** The right margin after the last column. */
export const edge = 3

/** The gutter: padding, the cursor bar, a space, the unread dot, a space. */
export const gutter = { pad: 2, bar: 1, gap: 1, dot: 1 } as const

/** Thread rows in the inbox. */
export const list = {
  sender: 20,
  count: 3,
  gap: 2,
  label: 9,
  time: 6,
  star: 1,
} as const

/** Messages in a thread: the fold chevron, then the sender. */
export const thread = { mark: 1, gap: 1, sender: 20, when: 18 } as const

/** The width message bodies and drafts wrap at. */
export const wrap = 72

/** The command palette's panel. */
export const palette = { left: 31, width: 90, rows: 15, key: 14 } as const

/** The statusline: the mode cell, and the position on the right. */
export const status = { mode: 5, pos: 6 } as const
