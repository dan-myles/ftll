# ftll-visual

| Rust | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| assets/ftll.css, assets/tokens-dark.css, assets/tokens-light.css | styles.blood |
| src/lib.rs, src/page.rs, src/chart.rs | page.blood |
| src/sanitize.rs | sanitize.blood, css.blood, raster.blood, sanitize_tests.blood |
| src/render.rs | layout.blood, render.blood, queue.blood |
| src/svgtext.rs | layout.blood, text.blood |
| examples/fixtures.rs | examples/fixtures.blood |
| examples/spike.rs | dropped, Blitz feasibility measurement |
| samples/1-chart.html, samples/2-table.html, samples/3-stats.html, samples/4-flow.html, samples/5-explainer.html, samples/6-long.html, samples/chart.json | samples/ under the same names |

Call sanitize or chart_html, then render_blocking with the bundled Space Grotesk
and JetBrains Mono bytes on a worker. Only start the worker and register a
renderer when std.os.target() == .MacOs. The Typography calls are macOS-only.
On other targets render_blocking returns Error.Render. Sanitizing documents
and exporting browser pages remain available on those targets. The package
uses XML scanning, SVG geometry, Core Text and PNG encoding without a browser.
Run the fixtures program with blood/visual/samples/* from the checkout and an
existing .snaps directory.

Style blocks and inline declarations share an allowlist. Native rendering
supports simple element, class, ID and universal selectors, inherited text
colour and size, spacing, fills, radii and basic grid and flex rows. Styles
are limited to 128 selectors and 512 KiB of applied declarations. Embedded
PNG, JPEG, GIF and WebP data images must match their declared type. There
are at most 32 images, four million source pixels and sixteen million output
pixels across images. Inline SVG uses the local geometry and text renderer.

Differences from Blitz include stricter markup rejection, no external or
CSS image requests, no complex selectors or nested rules, approximate line
breaks, table columns and font weights, and limited transformed SVG labels.
Browser export keeps allowed styles. The native renderer only applies the
subset above. Animated rasters are static.
Width, height, pixels, element count, bytes and depth are bounded. Use
style_version for the Blood cache. Call renderer(), fork worker with the two
font buffers, and submit through render. A handler can instead keep a sink
from the channel and call render_on with it outside the runtime lock. The
handler owns the sink and releases it once at shutdown.
The channel queues 16 jobs and a
caller waits at most ten seconds. A timed-out native call finishes on its
worker. Close the channel before joining workers, then release it.
