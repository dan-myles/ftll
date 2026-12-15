//! Renders the sample visuals the app's snapshot scenes show (`crates/ftll-ui/src/visual`):
//! the app never links Blitz, so its scenes show what the commander would have rendered.
//! `cargo run --release -p ftll-visual --example fixtures`

use std::path::Path;

use ftll_visual::{Theme, html_document, render_blocking};

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = root.join("../ftll-ui/assets/visual");
    std::fs::create_dir_all(&out).unwrap();
    for (sample, name) in [("2-table", "table"), ("4-flow", "flow")] {
        let html = std::fs::read_to_string(root.join("samples").join(format!("{sample}.html"))).unwrap();
        for (theme, tag) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
            let doc = html_document(&html, theme).unwrap();
            let png = render_blocking(&doc, theme, 680).unwrap();
            std::fs::write(out.join(format!("{name}-{tag}.png")), &png.bytes).unwrap();
            println!("{name}-{tag}: {}x{}", png.width, png.height);
        }
    }
}
