//! Runs canvas files through the Construct's compiler, a patch per line, and prints each refused
//! line. A Markdown file runs its ```canvas fences.
//! `cargo run -p ftll-canvas --no-default-features --example gallery -- docs/canvas/gallery/*.canvas`

use ftll_canvas::lang::{Compiler, Outcome};
use ftll_protocol::canvas::{CHIEF, Document, Origin, Patch};

fn main() {
    let mut refused = 0;
    for path in std::env::args().skip(1) {
        let mut source = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        if path.ends_with(".md") {
            // Only what's inside the ```canvas fences, in order, with other lines left blank so
            // line numbers match the file.
            let mut inside = false;
            let kept: Vec<&str> = source
                .lines()
                .map(|l| {
                    let fence = l.trim_start().starts_with("```");
                    let keep = inside && !fence;
                    if fence {
                        inside = !inside && l.trim() == "```canvas";
                    }
                    if keep { l } else { "" }
                })
                .collect();
            source = kept.join("\n");
        }
        let (mut doc, mut compiler, mut lines) = (Document::default(), Compiler::default(), 0);
        for (n, line) in source.lines().enumerate() {
            let why = match compiler.line(&doc, line) {
                Outcome::Nothing => continue,
                Outcome::Refused(why) => why,
                Outcome::Ops(ops) => {
                    let patch = Patch {
                        conversation: CHIEF.into(),
                        base: doc.revision,
                        revision: doc.revision + 1,
                        ops,
                        origin: Origin::Line {
                            item: "gallery".into(),
                            line: n as u32 + 1,
                        },
                    };
                    match doc.apply(&patch) {
                        Ok(()) => {
                            lines += 1;
                            continue;
                        }
                        Err(why) => format!("{why:?}"),
                    }
                }
            };
            refused += 1;
            println!("{path}:{}: {why}\n    {line}", n + 1);
        }
        println!("{path}: {lines} lines, {} nodes", doc.nodes.len());
    }
    if refused > 0 {
        println!("{refused} refused");
        std::process::exit(1);
    }
}
