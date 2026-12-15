//! The native frame budget of DESIGN-v3 section 8, judged from what a window reports: each
//! encoded frame (`App::on_frame_encoded`) and each presentation (`App::on_frame_presented`).
//! The binary collects; this decides, so the verdict is tested without a display.

/// What one encoded frame came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Drawn,
    Unchanged,
    Skipped,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub seq: u64,
    /// Seconds since the run began.
    pub at: f64,
    pub outcome: Outcome,
    /// Update plus encode, as Rune reports it.
    pub cpu_ms: Option<f64>,
}

/// A presentation: when frame `seq` reached the screen, or `None` when the system dropped it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Present {
    pub seq: u64,
    pub at: Option<f64>,
}

/// What a run measures, and so which budget it answers to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A reply streaming in the thread layout.
    Stream,
    /// The same, with the palette opening at `at` seconds.
    Palette { at: f64 },
    /// Nothing running: no frame after warm-up.
    Idle,
    /// Only live dither stepping (thinking, a download's edge).
    Live,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub frames: Vec<Frame>,
    pub presents: Vec<Present>,
    pub refresh_hz: Option<f64>,
    /// How long the run lasted.
    pub seconds: f64,
    /// How long it was meant to last.
    pub planned: Option<f64>,
}

/// The budget, DESIGN-v3 section 8.
pub const WARMUP_S: f64 = 1.0;
pub const REFRESH_HZ: f64 = 120.0;
pub const CPU_P99_MS: f64 = 2.0;
pub const PRESENT_P99_MS: f64 = 1000.0 / REFRESH_HZ + 1.0;
pub const PALETTE_WORST_MS: f64 = 8.0;
/// Live dither steps at 12 fps; a run with only that drawing stays under this.
pub const LIVE_FPS: f64 = 12.5;
/// A run that ends this much before its plan ended early.
pub const EARLY_S: f64 = 0.25;
/// A drawing run's measured frames leave no gap longer than this, from the end of warm-up to the
/// end of the run, so the numbers cover all of it.
pub const MAX_GAP_S: f64 = 0.25;
/// Drawn frames at the very end may still be on their way to the screen when the run stops.
pub const IN_FLIGHT: usize = 3;
/// Rune at this rev reports no per-frame GPU time; the verdict says so instead of passing it.
pub const GPU_TIME: &str = "not exposed by Rune at 1dc777f (FrameEncoded carries update and encode only)";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Verdict {
    pub failures: Vec<String>,
    pub drawn: usize,
    pub dropped: usize,
    pub cpu: Option<Percentiles>,
    pub present_interval: Option<Percentiles>,
    pub palette_worst_ms: Option<f64>,
    pub fps: f64,
}

impl Verdict {
    pub fn passes(&self) -> bool {
        self.failures.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Percentiles {
    pub n: usize,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
}

pub fn percentiles(v: &[f64]) -> Option<Percentiles> {
    if v.is_empty() {
        return None;
    }
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    let q = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
    Some(Percentiles {
        n: v.len(),
        p50: q(0.5),
        p95: q(0.95),
        p99: q(0.99),
        max: v[v.len() - 1],
    })
}

/// Judges `run` against the budget for `kind`. Frames in the first `WARMUP_S` are not judged.
/// A run that proves nothing fails rather than passing: on a display slower than 120 Hz, ended
/// before its plan, with no samples, or, for a drawing run, with a stretch it didn't measure.
pub fn verdict(run: &Run, kind: Kind) -> Verdict {
    let mut v = Verdict::default();
    match run.planned {
        Some(plan) if run.seconds < plan - EARLY_S => v.failures.push(format!(
            "the run ended at {:.2} s of a planned {plan:.2} s",
            run.seconds
        )),
        Some(plan) if plan <= WARMUP_S => v.failures.push(format!("a {plan:.2} s run is all warm-up")),
        None => v.failures.push("the run had no planned length".into()),
        _ => {}
    }
    let measured: Vec<&Frame> = run.frames.iter().filter(|f| f.at >= WARMUP_S).collect();
    let drawn: Vec<&&Frame> = measured.iter().filter(|f| f.outcome == Outcome::Drawn).collect();
    v.drawn = drawn.len();
    let span = (run.seconds - WARMUP_S).max(f64::EPSILON);
    v.fps = drawn.len() as f64 / span;
    match run.refresh_hz {
        Some(hz) if hz >= REFRESH_HZ - 1.0 => {}
        Some(hz) => v.failures.push(format!(
            "the display refreshes at {hz:.1} Hz, not {REFRESH_HZ}: no 120 Hz verdict"
        )),
        None => v.failures.push("the run reported no refresh rate".into()),
    }
    if kind == Kind::Idle {
        if !drawn.is_empty() {
            v.failures.push(format!(
                "{} frames drawn after warm-up with nothing running",
                drawn.len()
            ));
        }
        return v;
    }
    if drawn.is_empty() {
        v.failures.push("no frames drawn after warm-up".into());
        return v;
    }
    let mut edges: Vec<f64> = vec![WARMUP_S];
    edges.extend(drawn.iter().map(|f| f.at));
    edges.push(run.seconds);
    let gap = edges.windows(2).map(|w| w[1] - w[0]).fold(0.0, f64::max);
    if gap > MAX_GAP_S {
        v.failures.push(format!(
            "{:.2} s of the run went unmeasured; {} drawn frames do not cover {:.2} s",
            gap,
            drawn.len(),
            run.seconds - WARMUP_S
        ));
    }
    let report = |seq: u64| run.presents.iter().find(|p| p.seq == seq).map(|p| p.at.is_some());
    let last_reported = run.presents.iter().map(|p| p.seq).max();
    let unreported_tail = drawn
        .iter()
        .filter(|f| report(f.seq).is_none() && last_reported.is_none_or(|l| f.seq > l))
        .count();
    v.dropped = drawn
        .iter()
        .filter(|f| match report(f.seq) {
            Some(shown) => !shown,
            None => last_reported.is_some_and(|l| f.seq < l),
        })
        .count();
    if unreported_tail > IN_FLIGHT {
        v.dropped += unreported_tail;
    }
    let cpu: Vec<f64> = drawn.iter().filter_map(|f| f.cpu_ms).collect();
    v.cpu = percentiles(&cpu);
    let mut times: Vec<(u64, f64)> = run
        .presents
        .iter()
        .filter_map(|p| p.at.map(|at| (p.seq, at)))
        .filter(|(seq, _)| drawn.iter().any(|f| f.seq == *seq))
        .collect();
    times.sort_by(|a, b| a.1.total_cmp(&b.1));
    let intervals: Vec<f64> = times.windows(2).map(|w| (w[1].1 - w[0].1) * 1000.0).collect();
    v.present_interval = percentiles(&intervals);
    if kind == Kind::Live {
        if v.fps > LIVE_FPS {
            v.failures.push(format!(
                "{:.1} frames a second with only live dither stepping, more than 12",
                v.fps
            ));
        }
        return v;
    }
    match v.cpu {
        Some(p) if p.p99 > CPU_P99_MS => v
            .failures
            .push(format!("CPU p99 {:.3} ms, over {CPU_P99_MS} ms", p.p99)),
        None => v.failures.push("no CPU times reported".into()),
        _ => {}
    }
    match v.present_interval {
        Some(p) if p.p99 > PRESENT_P99_MS => v.failures.push(format!(
            "present interval p99 {:.2} ms, over {PRESENT_P99_MS:.2} ms",
            p.p99
        )),
        None => v.failures.push("no present times reported".into()),
        _ => {}
    }
    if v.dropped > 0 {
        v.failures
            .push(format!("{} drawn frames never reached the screen", v.dropped));
    }
    if let Kind::Palette { at } = kind {
        let opening = |t: f64| t >= at && t < at + 0.5;
        let frame_at = |seq: u64| drawn.iter().find(|f| f.seq == seq).map(|f| f.at);
        let cpu_worst = drawn
            .iter()
            .filter(|f| opening(f.at))
            .filter_map(|f| f.cpu_ms)
            .fold(0.0, f64::max);
        let present_worst = times
            .windows(2)
            .filter(|w| frame_at(w[1].0).is_some_and(opening))
            .map(|w| (w[1].1 - w[0].1) * 1000.0)
            .fold(0.0, f64::max);
        v.palette_worst_ms = Some(cpu_worst);
        if cpu_worst == 0.0 {
            v.failures.push("no frames while the palette opened".into());
        } else if cpu_worst > PALETTE_WORST_MS {
            v.failures.push(format!(
                "the palette's worst frame took {cpu_worst:.2} ms of CPU, over {PALETTE_WORST_MS} ms"
            ));
        }
        if present_worst > PRESENT_P99_MS {
            v.failures.push(format!(
                "a frame took {present_worst:.2} ms to follow the last while the palette opened"
            ));
        }
    }
    v
}

/// The verdict and its numbers as one JSON object.
pub fn json(kind: Kind, run: &Run, v: &Verdict) -> String {
    let p = |p: Option<Percentiles>| {
        p.map_or("null".to_string(), |p| {
            format!(
                "{{\"n\":{},\"p50\":{:.3},\"p95\":{:.3},\"p99\":{:.3},\"max\":{:.3}}}",
                p.n, p.p50, p.p95, p.p99, p.max
            )
        })
    };
    let failures: Vec<String> = v.failures.iter().map(|f| format!("{f:?}")).collect();
    format!(
        "{{\"kind\":{:?},\"pass\":{},\"failures\":[{}],\"refresh_hz\":{},\"seconds\":{:.2},\"planned\":{},\"drawn\":{},\"dropped\":{},\"fps\":{:.2},\"cpu_ms\":{},\"present_interval_ms\":{},\"palette_worst_ms\":{},\"gpu_ms\":null,\"gpu\":{:?}}}\n",
        format!("{kind:?}"),
        v.passes(),
        failures.join(","),
        run.refresh_hz.map_or("null".into(), |h| format!("{h:.2}")),
        run.seconds,
        run.planned.map_or("null".into(), |p| format!("{p:.2}")),
        v.drawn,
        v.dropped,
        v.fps,
        p(v.cpu),
        p(v.present_interval),
        v.palette_worst_ms.map_or("null".into(), |w| format!("{w:.3}")),
        GPU_TIME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run at `hz` drawing every vsync for `seconds`, with `cpu_ms` each and every frame shown.
    fn steady(hz: f64, seconds: f64, cpu_ms: f64) -> Run {
        let n = (hz * seconds) as u64;
        let frames = (0..n)
            .map(|i| Frame {
                seq: i,
                at: i as f64 / hz,
                outcome: Outcome::Drawn,
                cpu_ms: Some(cpu_ms),
            })
            .collect();
        let presents = (0..n)
            .map(|i| Present {
                seq: i,
                at: Some(i as f64 / hz + 0.004),
            })
            .collect();
        Run {
            frames,
            presents,
            refresh_hz: Some(hz),
            seconds,
            planned: Some(seconds),
        }
    }

    #[test]
    fn a_steady_120_hz_stream_passes() {
        let v = verdict(&steady(120.0, 10.0, 0.6), Kind::Stream);
        assert!(v.passes(), "{:?}", v.failures);
        assert_eq!(v.dropped, 0);
    }

    #[test]
    fn a_60_hz_display_gives_no_120_hz_verdict() {
        let v = verdict(&steady(60.0, 10.0, 0.6), Kind::Stream);
        assert!(
            v.failures.iter().any(|f| f.contains("no 120 Hz verdict")),
            "{:?}",
            v.failures
        );
    }

    #[test]
    fn a_run_with_no_samples_fails() {
        let run = Run {
            refresh_hz: Some(120.0),
            seconds: 10.0,
            planned: Some(10.0),
            ..Run::default()
        };
        assert!(!verdict(&run, Kind::Stream).passes());
    }

    #[test]
    fn slow_cpu_and_dropped_presents_fail() {
        let mut run = steady(120.0, 10.0, 3.0);
        run.presents[500].at = None;
        let v = verdict(&run, Kind::Stream);
        assert!(
            v.failures.iter().any(|f| f.contains("CPU p99")),
            "{:?}",
            v.failures
        );
        assert!(
            v.failures.iter().any(|f| f.contains("never reached the screen")),
            "{:?}",
            v.failures
        );
    }

    #[test]
    fn a_long_present_gap_fails() {
        let mut run = steady(120.0, 10.0, 0.6);
        for p in run.presents.iter_mut().skip(600) {
            p.at = p.at.map(|t| t + 0.03);
        }
        for p in run.presents.iter_mut().skip(300).take(30) {
            p.at = p.at.map(|t| t + (p.seq % 2) as f64 * 0.012);
        }
        let v = verdict(&run, Kind::Stream);
        assert!(
            v.failures.iter().any(|f| f.contains("present interval p99")),
            "{:?}",
            v.failures
        );
    }

    #[test]
    fn warm_up_frames_are_not_judged() {
        let mut run = steady(120.0, 10.0, 0.6);
        run.frames[3].cpu_ms = Some(40.0);
        assert!(verdict(&run, Kind::Stream).passes());
    }

    #[test]
    fn idle_fails_on_any_frame_after_warm_up() {
        let mut run = Run {
            refresh_hz: Some(120.0),
            seconds: 10.0,
            planned: Some(10.0),
            ..Run::default()
        };
        run.frames.push(Frame {
            seq: 0,
            at: 0.0,
            outcome: Outcome::Drawn,
            cpu_ms: Some(1.0),
        });
        assert!(verdict(&run, Kind::Idle).passes(), "the first frame is warm-up");
        run.frames.push(Frame {
            seq: 1,
            at: 4.0,
            outcome: Outcome::Drawn,
            cpu_ms: Some(0.2),
        });
        assert!(!verdict(&run, Kind::Idle).passes());
    }

    #[test]
    fn live_dither_faster_than_12_fps_fails() {
        assert!(
            verdict(&steady(120.0, 10.0, 0.2), Kind::Live)
                .failures
                .iter()
                .any(|f| f.contains("live dither"))
        );
        let mut slow = steady(120.0, 10.0, 0.2);
        slow.frames.retain(|f| f.seq % 10 == 0);
        assert!(
            verdict(&slow, Kind::Live).passes(),
            "{:?}",
            verdict(&slow, Kind::Live).failures
        );
    }

    #[test]
    fn the_palettes_worst_frame_is_judged() {
        let mut run = steady(120.0, 10.0, 0.6);
        let opening = run.frames.iter().position(|f| f.at >= 5.0).unwrap_or(0);
        run.frames[opening + 2].cpu_ms = Some(9.5);
        let v = verdict(&run, Kind::Palette { at: 5.0 });
        assert_eq!(v.palette_worst_ms, Some(9.5));
        assert!(
            v.failures.iter().any(|f| f.contains("palette's worst frame")),
            "{:?}",
            v.failures
        );
    }

    #[test]
    fn the_report_says_gpu_time_is_unavailable() {
        let run = steady(120.0, 2.0, 0.5);
        let out = json(Kind::Stream, &run, &verdict(&run, Kind::Stream));
        assert!(
            out.contains("\"pass\":true") && out.contains("\"gpu_ms\":null") && out.contains("not exposed"),
            "{out}"
        );
    }

    fn fails_with(run: &Run, kind: Kind, what: &str) {
        let v = verdict(run, kind);
        assert!(
            v.failures.iter().any(|f| f.contains(what)),
            "{what:?} in {:?}",
            v.failures
        );
    }

    #[test]
    fn a_discarded_last_frame_is_a_drop() {
        let mut run = steady(120.0, 10.0, 0.6);
        if let Some(last) = run.presents.last_mut() {
            last.at = None;
        }
        fails_with(&run, Kind::Stream, "1 drawn frames never reached the screen");
    }

    #[test]
    fn frames_never_reported_past_the_last_present_are_drops_beyond_those_in_flight() {
        let mut run = steady(120.0, 10.0, 0.6);
        run.presents.truncate(run.presents.len() - IN_FLIGHT);
        assert!(
            verdict(&run, Kind::Stream).passes(),
            "the last few may be in flight"
        );
        run.presents.truncate(run.presents.len() - 60);
        fails_with(&run, Kind::Stream, "never reached the screen");
    }

    #[test]
    fn three_measured_frames_do_not_prove_a_ten_second_run() {
        let mut run = steady(120.0, 10.0, 0.6);
        run.frames.truncate(123);
        run.presents.truncate(123);
        fails_with(&run, Kind::Stream, "went unmeasured");
    }

    #[test]
    fn a_stall_in_the_middle_fails() {
        let mut run = steady(120.0, 10.0, 0.6);
        run.frames.retain(|f| !(4.0..5.0).contains(&f.at));
        fails_with(&run, Kind::Stream, "went unmeasured");
    }

    #[test]
    fn a_run_that_ends_early_or_has_no_plan_fails() {
        let mut run = steady(120.0, 3.0, 0.6);
        run.planned = Some(10.0);
        fails_with(&run, Kind::Stream, "ended at 3.00 s of a planned 10.00 s");
        run.planned = None;
        fails_with(&run, Kind::Idle, "no planned length");
    }
}
