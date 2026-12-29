# Transcript figures

The transcript keeps the original code lines and assigns closed fences to the
desktop picture worker as they become visible. Only the headless snapshot path
uses the synchronous picture dispatcher. A serial identifies the pending line.
The height index retains the scroll anchor and the source remains available to
search, selection and Copy source. Click a rendered figure to enlarge it.
Run `scripts/ui-snaps.sh diagrams` for both themes.

There is no HTML interpreter, external loader, click directive or TeX macro
expansion. A request has at most 8192 bytes, 128 diagram lines, 40 nodes,
56 edges, 240 paths and 320 marks. Math has a 4096 byte limit, 240 atoms,
18 nesting levels and at most 16 rows by 10 columns. A paragraph contributes
at most 12 inline formulas. Unsupported blocks stay in the named source frame.
Unsupported inline math retains its literal source in a code span.

Flowchart labels accept explicit line breaks and literal comparisons. The
styles.blood parser reads hex stroke or fill tints from style, classDef,
class, inline class suffixes and linkStyle. It ignores other declarations.
Nested subgraphs share the outer direction. Links to a group use its first
or last declared member.

All 17 Mermaid families have a renderer. Syntax and layout are a subset.
Mind maps grow to the right and omit icons. Journeys show numeric scores
and actor names on each row. Timelines run vertically. XY series need
matching lengths and explicit ranges clip outliers. Ticks use five stops.
Quadrants use simplified point styles. Sankey rejects cycles and bands
under 0.2 layout units. Block arrows use glyphs. Requirement containment
uses a labelled arrow. C4 uses ranked cards and ignores layout and style
updates. Unknown C4 endpoints and malformed diagrams fall back to source.
Nested sequence fragments, composite states, full class
generics, arbitrary LaTeX environments and macro definitions are missing.
Gantt accepts ISO dates with optional hours and minutes and slash dates
with an explicit day or month first. Its ticks are automatic. Arbitrary
date formats, named weekday exclusions and sub-minute units are missing.
Git graphs have up to 12 branches and 40 commits. Branch order and
top-down and bottom-up layouts are supported. Graph layout uses estimated label widths. Dense crossings, long labels,
subgraph boundaries and parallel links can overlap. Line patterns, some
arrowheads and actor shapes are simplified. Math uses the app font and
Unicode mathematical letters. Kerning, stretchable glyphs, accents and
font commands differ from TeX. Dollar recognition handles standalone display
paragraphs and simple inline spans, without full Markdown nesting across
a formula. This package does not change the separate decision preview.
