# ftll-chart

| Rust | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| src/lib.rs | ftll.chart namespace across the package |
| src/spec.rs | spec.blood, spec_tests.blood |
| src/layout.rs | layout.blood, scale.blood, marks.blood |
| src/svg.rs | svg.blood, legend positions in layout.blood |

Use checked(json) then layout(spec, width). The plot carries geometry and
colour roles for native drawing. svg(plot, colours, false) omits text and
legend for callers that draw text themselves. Coordinates use f64.
