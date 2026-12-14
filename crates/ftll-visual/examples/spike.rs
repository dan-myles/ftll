//! The V1 spike: render the documents in `samples/` in dark and light through the real pipeline
//! (sanitize, FTLL's stylesheet, Blitz), print the timings.
//! `cargo run --release -p ftll-visual --example spike -- <out dir>`

use std::path::Path;
use std::time::Instant;

use ftll_visual::{Theme, html_document, render_blocking};

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "spike-out".into());
    std::fs::create_dir_all(&out).unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| {
            let p = e.ok()?.path();
            (p.extension()? == "html").then_some(p)
        })
        .collect();
    names.sort();
    for theme in [Theme::Dark, Theme::Light] {
        for p in &names {
            let html = std::fs::read_to_string(p).unwrap();
            let t0 = Instant::now();
            let doc = html_document(&html, theme).unwrap();
            let t1 = Instant::now();
            let png = render_blocking(&doc, theme, 680).unwrap();
            let t2 = Instant::now();
            let name = p.file_stem().unwrap().to_string_lossy();
            let tag = if theme.dark() { "dark" } else { "light" };
            std::fs::write(Path::new(&out).join(format!("{name}-{tag}.png")), &png.bytes).unwrap();
            println!(
                "{name:12} {tag:5} {}x{} sanitize {:5.1} ms  render+png {:6.1} ms  {} KB{}",
                png.width,
                png.height,
                (t1 - t0).as_secs_f64() * 1e3,
                (t2 - t1).as_secs_f64() * 1e3,
                png.bytes.len() / 1024,
                if png.cut { " (cut)" } else { "" }
            );
        }
    }
    // FTLL's own chart: the layout's marks as SVG, its labels as HTML text in Space Grotesk.
    let spec: ftll_chart::Spec =
        serde_json::from_str(&std::fs::read_to_string(dir.join("chart.json")).unwrap()).unwrap();
    spec.check().unwrap();
    for theme in [Theme::Dark, Theme::Light] {
        let tag = if theme.dark() { "dark" } else { "light" };
        let t0 = Instant::now();
        let doc = ftll_visual::chart::chart_document(&spec, theme, 680);
        let png = render_blocking(&doc, theme, 680).unwrap();
        std::fs::write(
            Path::new(&out).join(format!("7-chart-spec-{tag}.png")),
            &png.bytes,
        )
        .unwrap();
        println!(
            "7-chart-spec {tag:5} {}x{} layout+render+png {:6.1} ms",
            png.width,
            png.height,
            t0.elapsed().as_secs_f64() * 1e3
        );
    }
}
