/*
 * Renders the site's icons and its Open Graph card into public/, from the
 * same components the page draws, through headless Chrome:
 *
 *   bun scripts/images.tsx            (from web/apps/site)
 *
 * The icon is the app's: the pixel F with its dithered trail on the dark
 * tile (`app_icon` and `pixel_f` in native/crates/ftll-design/src/theme/logo.rs).
 * Run it again after changing the mark, the band or the card, and commit
 * what it writes.
 */
import { mkdtemp, rm } from "node:fs/promises"
import { tmpdir } from "node:os"
import path from "node:path"
import { renderToStaticMarkup } from "react-dom/server"

import { MobiusStill } from "#site/features/site/home-screen/mobius-figure/still.tsx"
import { Wordmark } from "#site/features/site/home-screen/wordmark.tsx"

const CHROME =
  process.env.CHROME ??
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
const PUBLIC = path.join(import.meta.dir, "../public")
const FONTS = path.join(PUBLIC, "fonts")

const GROUND = "#171816"
const INK = "#f4f3ed"
const INK_3 = "#a6a7a0"
const EDGE = "rgb(255 255 255 / 0.25)"

/** The F's pixel rows (`mark::ROWS`, columns 0 to 5). */
const F = [
  "######",
  "######",
  "##....",
  "#####.",
  "#####.",
  "##....",
  "##....",
  "##....",
  "##....",
]
const BAYER = [
  [0, 8, 2, 10],
  [12, 4, 14, 6],
  [3, 11, 1, 9],
  [15, 7, 13, 5],
]
const TRAIL = 4

/** The pixel F with its trail, in a box 10 pixels wide and 9 tall. */
const markRects = () => {
  const rects: string[] = []
  for (const [y, row] of F.entries()) {
    for (const run of row.matchAll(/#+/gu)) {
      rects.push(
        `M${run.index + TRAIL} ${y}h${run[0].length}v1h-${run[0].length}z`,
      )
    }
  }
  // Behind the stem's two foot rows: densest beside it, a few half-pixels at the
  // far end. Each pixel holds four half-pixels, kept in Bayer order.
  const halves = [7, 8].flatMap((row) =>
    Array.from({ length: TRAIL * 4 }, (_, i) => ({
      col: Math.floor(i / 4),
      row,
      sx: i % 2,
      sy: Math.floor(i / 2) % 2,
    })),
  )
  for (const { col, row, sx, sy } of halves) {
    const threshold =
      ((BAYER[(row * 2 + sy) % 4]?.[(col * 2 + sx) % 4] ?? 0) + 0.5) / 16
    if (threshold < (col + 1) / (TRAIL + 1)) {
      rects.push(`M${col + sx / 2} ${row + sy / 2}h.5v.5h-.5z`)
    }
  }
  return rects.join("")
}

/** The app icon, `side` square; `rounded` for the tile, square for iOS to mask. */
const icon = (rounded: boolean) => {
  // As app_icon: the mark spans 0.56 × 1.15 of the side, a pixel and a half left of centre.
  const px = (100 * 0.56 * 1.15) / 10
  const x = 50 - (10 * px) / 2 - 1.5 * px
  const y = 50 - (9 * px) / 2
  const radius = rounded ? 22.5 : 0
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><rect width="100" height="100" rx="${radius}" fill="${GROUND}"/><path transform="translate(${x.toFixed(2)} ${y.toFixed(2)}) scale(${px.toFixed(3)})" fill="${INK}" d="${markRects()}"/></svg>`
}

const page = (body: string, width: number, height: number) => `<!doctype html>
<html><head><meta charset="utf-8"><style>
@font-face { font-family: "Space Grotesk"; font-weight: 300 700; src: url("file://${FONTS}/space-grotesk.woff2"); }
@font-face { font-family: "JetBrains Mono"; src: url("file://${FONTS}/jetbrains-mono.woff2"); }
html, body { margin: 0; width: ${width}px; height: ${height}px; overflow: hidden; background: ${GROUND}; color: ${INK}; }
</style></head><body>${body}</body></html>`

const card = () => {
  const band = renderToStaticMarkup(<MobiusStill />)
  const mark = renderToStaticMarkup(<Wordmark className="mark" />)
  const tick = (x: string, y: string) =>
    `<i style="position:absolute;${x};${y};width:19px;height:19px;background:linear-gradient(${INK_3},${INK_3}) center/1px 100% no-repeat,linear-gradient(${INK_3},${INK_3}) center/100% 1px no-repeat"></i>`
  return `<div style="position:absolute;inset:28px;border:1px solid ${EDGE};font-family:'Space Grotesk'">
  ${tick("left:-10px", "top:-10px")}${tick("right:-10px", "top:-10px")}${tick("left:-10px", "bottom:-10px")}${tick("right:-10px", "bottom:-10px")}
  <style>.mark{position:absolute;left:44px;top:44px;height:22px;width:auto}.mobius-still{position:absolute;right:0;top:20px;width:620px;height:560px;color:${INK}}</style>
  ${mark}${band}
  <h1 style="position:absolute;left:44px;bottom:84px;margin:0;font-weight:500;font-size:84px;line-height:1;letter-spacing:-0.03em;width:560px">Something is coming.</h1>
  <p style="position:absolute;left:44px;bottom:42px;margin:0;font:11px/16px 'JetBrains Mono';letter-spacing:0.035em;color:${INK_3}">FTLL: a native client for coding agents</p>
</div>`
}

/** An .ico holding one PNG, which every browser that asks for /favicon.ico reads. */
const ico = (png: Uint8Array, side: number) => {
  const header = new Uint8Array(22)
  const view = new DataView(header.buffer)
  view.setUint16(2, 1, true)
  view.setUint16(4, 1, true)
  header[6] = side
  header[7] = side
  view.setUint16(10, 1, true)
  view.setUint16(12, 32, true)
  view.setUint32(14, png.byteLength, true)
  view.setUint32(18, 22, true)
  return new Uint8Array([...header, ...png])
}

const shoot = async (
  dir: string,
  name: string,
  html: string,
  width: number,
  height: number,
) => {
  const source = path.join(dir, `${name}.html`)
  const out = path.join(dir, `${name}.png`)
  await Bun.write(source, html)
  const run = Bun.spawn(
    [
      CHROME,
      "--headless=new",
      "--hide-scrollbars",
      "--force-device-scale-factor=1",
      "--default-background-color=00000000",
      `--window-size=${width},${height}`,
      "--virtual-time-budget=2000",
      `--screenshot=${out}`,
      `file://${source}`,
    ],
    { stderr: "ignore", stdout: "ignore" },
  )
  if ((await run.exited) !== 0) {
    throw new Error(`Chrome could not render ${name}`)
  }
  return new Uint8Array(await Bun.file(out).arrayBuffer())
}

const dir = await mkdtemp(path.join(tmpdir(), "ftll-site-images-"))
try {
  const tile = icon(true)
  await Bun.write(path.join(PUBLIC, "favicon.svg"), `${tile}\n`)
  const square = (side: number) =>
    page(
      icon(false).replace("<svg ", `<svg width="${side}" height="${side}" `),
      side,
      side,
    )
  const rounded = (side: number) =>
    page(
      tile.replace("<svg ", `<svg width="${side}" height="${side}" `),
      side,
      side,
    ).replace(`background: ${GROUND}`, "background: transparent")
  await Bun.write(
    path.join(PUBLIC, "apple-touch-icon.png"),
    await shoot(dir, "apple", square(180), 180, 180),
  )
  await Bun.write(
    path.join(PUBLIC, "icon-192.png"),
    await shoot(dir, "192", square(192), 192, 192),
  )
  await Bun.write(
    path.join(PUBLIC, "icon-512.png"),
    await shoot(dir, "512", square(512), 512, 512),
  )
  await Bun.write(
    path.join(PUBLIC, "favicon.ico"),
    ico(await shoot(dir, "32", rounded(32), 32, 32), 32),
  )
  await Bun.write(
    path.join(PUBLIC, "og.png"),
    await shoot(dir, "og", page(card(), 1200, 630), 1200, 630),
  )
} finally {
  await rm(dir, { force: true, recursive: true })
}
