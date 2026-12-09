//! `ftll-gallery`: every component of DESIGN.md section 5 in every state, the rune-kit bridge,
//! and the reference screens, as named scenes for `--snap`.
//!
//! ```sh
//! cargo run -p ftll-design --bin ftll-gallery -- --scene-sizes   # every scene and its window size
//! cargo run -p ftll-design --bin ftll-gallery -- --snap out.png --scene screen/thread --settle
//! FTLL_NO_BLUR=1 cargo run --release -p ftll-design --bin ftll-gallery -- --native --trace t.jsonl --scene perf/thread-streaming
//! ```
//!
//! `FTLL_NO_BLUR=1` draws every material without its backdrop blur, to price the glass.
//! `FTLL_RUN_SECONDS=10` quits after that long, `FTLL_PALETTE_AT=5` opens the palette then, and
//! `FTLL_FRAME_STATS=out.json` writes the frame timing of the run (see `perf`).
//! `FTLL_TRANSLUCENT=1` opens the window with the sidebar as a native material. In a window, `k`
//! toggles the palette, `a` the approval, `s` restarts the stream.

use ftll_design::gallery::{self, G};
use ftll_design::window::WindowLook;

fn flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| v == "1")
}

fn seconds(name: &str) -> Option<f64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

fn init() -> G {
    G {
        no_blur: flag("FTLL_NO_BLUR"),
        timed: gallery::TimedRun {
            palette_at: seconds("FTLL_PALETTE_AT"),
            quit_at: seconds("FTLL_RUN_SECONDS"),
        },
        look: WindowLook {
            translucent: flag("FTLL_TRANSLUCENT"),
            ..gallery::LOOK
        },
        ..G::default()
    }
}

fn main() {
    if std::env::args().any(|a| a == "--scene-sizes") {
        for (scene, _) in gallery::SCENES {
            let (w, h) = gallery::size(scene);
            println!("{scene} {w}x{h}");
        }
        return;
    }
    let look = WindowLook {
        translucent: flag("FTLL_TRANSLUCENT"),
        ..gallery::LOOK
    };
    perf::attach(gallery::app(init, look)).run();
}

mod perf {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use ftll_design::gallery::G;
    use ftll_design::gallery::meter::{self, Frame, Kind, Outcome, Present, Run};
    use rune::{App, FrameOutcome, Tx};

    struct Meter {
        path: String,
        kind: Kind,
        start: Instant,
        run: Mutex<Run>,
    }

    static METER: OnceLock<Meter> = OnceLock::new();

    fn kind() -> Result<Kind, String> {
        match std::env::var("FTLL_RUN_KIND").as_deref() {
            Ok("stream") | Err(_) => Ok(Kind::Stream),
            Ok("palette") => super::seconds("FTLL_PALETTE_AT")
                .map(|at| Kind::Palette { at })
                .ok_or_else(|| "FTLL_RUN_KIND=palette needs FTLL_PALETTE_AT".into()),
            Ok("idle") => Ok(Kind::Idle),
            Ok("live") => Ok(Kind::Live),
            Ok(other) => Err(format!("unknown FTLL_RUN_KIND {other:?}")),
        }
    }

    pub fn attach(app: App<G>) -> App<G> {
        let Ok(path) = std::env::var("FTLL_FRAME_STATS") else {
            return app;
        };
        let kind = kind().unwrap_or_else(|e| {
            eprintln!("ftll-gallery: {e}");
            std::process::exit(2)
        });
        METER.get_or_init(|| Meter {
            path,
            kind,
            start: Instant::now(),
            run: Mutex::new(Run {
                planned: super::seconds("FTLL_RUN_SECONDS"),
                ..Run::default()
            }),
        });
        if let Some(seconds) = super::seconds("FTLL_RUN_SECONDS") {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs_f64(seconds + 5.0));
                eprintln!("ftll-gallery: the run did not end on its own");
                std::process::exit(3);
            });
        }
        app.on_frame_encoded(|f| {
            let m = METER.get().expect("attached");
            let outcome = match f.outcome() {
                FrameOutcome::Drawn => Outcome::Drawn,
                FrameOutcome::Unchanged => Outcome::Unchanged,
                _ => Outcome::Skipped,
            };
            let cpu_ms = f.update_ms().zip(f.encode_ms()).map(|(u, e)| u + e);
            let mut run = m.run.lock().unwrap_or_else(|e| e.into_inner());
            run.refresh_hz = run.refresh_hz.or(f.refresh_hz());
            run.frames.push(Frame {
                seq: f.seq(),
                at: (f.at() - m.start).as_secs_f64(),
                outcome,
                cpu_ms,
            });
        })
        .on_frame_presented(|p| {
            let m = METER.get().expect("attached");
            let at = p
                .presented_at()
                .map(|t| t.saturating_duration_since(m.start).as_secs_f64());
            m.run
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .presents
                .push(Present { seq: p.seq(), at });
        })
        .on_quit(|_: &mut G, _: &mut Tx| write())
    }

    fn write() {
        let Some(m) = METER.get() else { return };
        let mut run = m.run.lock().unwrap_or_else(|e| e.into_inner());
        run.seconds = m.start.elapsed().as_secs_f64();
        let verdict = meter::verdict(&run, m.kind);
        let report = meter::json(m.kind, &run, &verdict);
        match std::fs::write(&m.path, &report) {
            Ok(()) => print!("{report}"),
            Err(e) => {
                eprintln!("ftll-gallery: could not write {}: {e}", m.path);
                std::process::exit(4);
            }
        }
    }
}
