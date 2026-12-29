# ftll-visual

| Rust | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| assets/ftll.css, assets/tokens-dark.css, assets/tokens-light.css | styles.blood |
| src/lib.rs, src/page.rs, src/chart.rs | page.blood |
| src/sanitize.rs | sanitize.blood, sanitize_tests.blood |
| src/render.rs | layout.blood, render.blood |
| src/svgtext.rs | layout.blood, text.blood |
| examples/fixtures.rs | examples/fixtures.blood |
| examples/spike.rs | dropped, Blitz feasibility measurement |
| samples/1-chart.html, samples/2-table.html, samples/3-stats.html, samples/4-flow.html, samples/5-explainer.html, samples/6-long.html, samples/chart.json | samples/ under the same names |

Call sanitize or chart_html, then render_blocking with the bundled Space Grotesk
and JetBrains Mono bytes on a worker. Provide Typography on macOS. The package
uses XML scanning, SVG geometry, Core Text and PNG encoding without a browser.
Run the fixtures program with blood/visual/samples/* from the checkout and an
existing .snaps directory.

Differences from Blitz include stricter markup rejection, no style blocks,
no images, approximate line breaks, table columns and font weights, and limited
support for CSS and transformed SVG labels. Browser export retains inline styles.
Pending work includes cache versioning, a bounded worker queue and the caller
deadline. Width, height, pixels, element count, bytes and depth are bounded.
