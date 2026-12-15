# apps/site decisions

Why this code works as it does, one bullet per decision, each starting with the code it covers.

- `src/lib/mobius.ts`: the band's surface, pose and projection live in one module that both the
  server's SVG still (`mobius-figure/still.tsx`) and the WebGL shader (`mobius-figure/renderer.ts`,
  which inlines `lens`) read, so the live drawing's first frame lands exactly on the still one and
  the crossfade shows no jump.
- `mobius-figure/still.tsx`: the still frame is inline SVG the server renders, sorted into four
  depth layers of one path each (about 20 KB of markup), so the first paint already shows the
  figure, a browser without WebGL2 keeps it, and visitors who ask for reduced motion get it as a
  finished drawing rather than a paused animation.
- `mobius-figure/renderer.ts`: raw WebGL2 instead of three.js. The scene is two draw calls of
  static vertices projected in the vertex shader; the chunk is about 2.4 KB gzipped against three.js's
  roughly 150 KB. It loads with `import()` 1.5 s after the page's `load` event, at the next idle
  moment (`mobius-figure/index.tsx`, `afterLoad`), and compiles its shaders through
  `KHR_parallel_shader_compile`, checked once a frame, so its setup never forms a long task:
  starting it during hydration cost a 641 ms task and a mobile Performance of 87 (D1's Lighthouse
  run); deferred, Lighthouse mobile scores 100 with no blocking time.
- `mobius-figure/renderer.ts` (`running`): the loop runs only while the canvas intersects the
  viewport and the tab is visible, and never under `prefers-reduced-motion`; the pointer lean is
  for mouse pointers only, so a phone never redraws for a scroll.
- `mobius-figure/index.tsx` (`animate`): the renderer starts from the canvas's ref callback, which
  returns its cleanup (React 19), so the page needs no `useEffect`.
- `src/styles/globals.css`: one theme per appearance, following the visitor's `prefers-color-scheme`,
  with `ftll_design::theme`'s own inks and grounds. Both appearances are FTLL's, so the site has no
  toggle. The Open Graph card and the app icon are dark, as the app icon is in either appearance.
- `src/styles/globals.css` (`@font-face`): Space Grotesk and JetBrains Mono are self-hosted
  (`public/fonts`, with their OFL licence files), subset to Latin as WOFF2 (27 KB and 38 KB) with
  `pyftsubset`, and Space Grotesk is preloaded for the headline. Metric-matched local fallbacks keep
  the swap from shifting the layout.
- `src/lib/page.ts` (`origin`): Open Graph needs absolute URLs and the site has no fixed domain yet,
  so the server takes the origin from the request and the browser from its location. When a host is
  chosen, a fixed origin can replace it.
- `serve.ts`: production runs on Bun directly: static files from memory with Brotli and gzip copies
  made once at start, hashed assets cached for a year, and everything else through TanStack Start's
  fetch handler. No adapter or extra server dependency.
- `scripts/images.tsx`: the icons and the Open Graph card are rendered from the page's own
  components (`MobiusStill`, `Wordmark`) and the app's pixel F, through headless Chrome, and the
  results are committed to `public/`. No image service runs at request time.
- No notify-me field: collecting addresses needs a backend and somewhere to keep them, which the
  site doesn't have until billing brings one.
- `src/styles/globals.css` (`.caption`): instrument captions are 12 px on phones and the app's 11 px
  from 40rem up. The page has so little copy that at 11 px the captions were 43% of its text, under
  Lighthouse's legible-size bar.
- `vite.config.ts` (`NITRO_PRESET`): Nitro wraps the server only for a hosting build that names its preset, so `bun run build` and `serve.ts` stay as they are. The Vercel deploy in `web/infra` builds with `NITRO_PRESET=vercel`, which writes `.vercel/output` (Vercel's Build Output API) and pins the function runtime to `nodejs24.x`, since Nitro would otherwise take it from whichever Node runs the build. TanStack's and Vercel's hosting guides both deploy Start through `nitro/vite`.
