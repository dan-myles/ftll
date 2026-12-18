//! The canvas budgets that need no window (`docs/GENERATIVE-CANVAS.md` §7): compiling a line,
//! applying a patch, and a streamed reply's line from its last byte to its applied patch. Run in
//! release over G3's gallery:
//!
//! ```sh
//! cargo run -p ftll-canvas --release --example budgets -- docs/canvas/gallery [json-out-dir]
//! ```
//!
//! With a second argument it also writes each gallery canvas as the JSON ops it compiles to, the
//! form a tool call would carry, for the token comparison.

use std::time::Instant;

use ftll_canvas::lang::{Compiler, Outcome, Stream};
use ftll_protocol::canvas::{Document, Op, Origin, Patch};

fn patch(doc: &Document, ops: Vec<Op>) -> Patch {
    Patch {
        conversation: "chief".into(),
        base: doc.revision,
        revision: doc.revision + 1,
        ops,
        origin: Origin::Tool,
    }
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() as f64 - 1.0) * p).round() as usize]
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().unwrap_or_else(|| "docs/canvas/gallery".into());
    let json_out = args.next();
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("the gallery folder")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "canvas"))
        .collect();
    files.sort();

    let (mut compile, mut apply, mut stream_line) = (Vec::new(), Vec::new(), Vec::new());
    let mut refused = Vec::new();
    let mut largest = Document::default();
    for file in &files {
        let source = std::fs::read_to_string(file).expect("a gallery file");
        let mut doc = Document::default();
        let mut compiler = Compiler::default();
        let mut all_ops = Vec::new();
        for (n, line) in source.lines().enumerate() {
            let t = Instant::now();
            let outcome = compiler.line(&doc, line);
            let compiled = t.elapsed().as_secs_f64() * 1e3;
            match outcome {
                Outcome::Ops(ops) => {
                    compile.push(compiled);
                    all_ops.push(ops.clone());
                    let p = patch(&doc, ops);
                    let t = Instant::now();
                    doc.apply(&p).expect("a compiled patch applies");
                    apply.push(t.elapsed().as_secs_f64() * 1e3);
                }
                Outcome::Nothing => {}
                Outcome::Refused(why) => refused.push(format!("{}:{}: {why}", file.display(), n + 1)),
            }
        }
        if let Some(out) = &json_out {
            let name = file.file_stem().unwrap().to_string_lossy().to_string();
            let json = serde_json::to_string(&all_ops).unwrap();
            std::fs::write(format!("{out}/{name}.json"), json).unwrap();
        }

        // Streamed: the reply arrives in 4-byte deltas (about a token each); time each line from
        // the delta that finished it to its patch applied.
        let reply = format!("Here is what I'd do.\n\n```canvas\n{source}```\nThat's the plan.\n");
        let mut s = Stream::default();
        let mut compiler = Compiler::default();
        let mut doc = Document::default();
        for chunk in reply.as_bytes().chunks(4) {
            let t = Instant::now();
            for line in s.push(std::str::from_utf8(chunk).unwrap_or("")) {
                if let Outcome::Ops(ops) = compiler.line(&doc, &line.text) {
                    let p = patch(&doc, ops);
                    doc.apply(&p).expect("a compiled patch applies");
                    stream_line.push(t.elapsed().as_secs_f64() * 1e3);
                }
            }
        }
        if doc.nodes.len() > largest.nodes.len() {
            largest = doc;
        }
    }

    // A typical patch on a full canvas: one node's props, and a new node.
    let mut doc = largest.clone();
    while doc.nodes.len() < 200 {
        let n = doc.nodes.len();
        let mut c = Compiler::default();
        let Outcome::Ops(ops) = c.line(
            &doc,
            &format!("filler{n} = label \"Filler {n}\" \"note\" at={n},40"),
        ) else {
            panic!("filler compiles")
        };
        doc.apply(&patch(&doc, ops)).unwrap();
    }
    let target = doc.nodes[doc.nodes.len() / 2].id.clone();
    let mut typical = Vec::new();
    for k in 0..10_000 {
        let mut c = Compiler::default();
        let line = format!("{target} -> alpha={}", (k % 10) as f32 / 10.0);
        let Outcome::Ops(ops) = c.line(&doc, &line) else {
            panic!("set compiles")
        };
        let p = patch(&doc, ops);
        let t = Instant::now();
        doc.apply(&p).unwrap();
        typical.push(t.elapsed().as_secs_f64() * 1e3);
    }

    println!("gallery: {} canvases from {dir}", files.len());
    println!(
        "compile a line: p50 {:.4} ms, p99 {:.4} ms over {} lines",
        pct(&mut compile.clone(), 0.5),
        pct(&mut compile, 0.99),
        apply.len()
    );
    println!(
        "apply a line's patch (empty to full canvas): p50 {:.4} ms, p99 {:.4} ms",
        pct(&mut apply.clone(), 0.5),
        pct(&mut apply, 0.99)
    );
    println!(
        "apply a typical patch on a {}-node canvas: p50 {:.4} ms, p99 {:.4} ms over 10000",
        doc.nodes.len(),
        pct(&mut typical.clone(), 0.5),
        pct(&mut typical, 0.99)
    );
    println!(
        "streamed line, last delta to patch applied: p50 {:.4} ms, p99 {:.4} ms over {} lines",
        pct(&mut stream_line.clone(), 0.5),
        pct(&mut stream_line, 0.99),
        stream_line.len()
    );
    println!("refused lines: {}", refused.len());
    for r in refused {
        println!("  {r}");
    }
}
