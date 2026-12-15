//! The composer's events from a real OpenCode 2.4.6 stream: the context window after each model
//! call. Which execution starts are runs of their own is the session task's call (`session.rs`).

use ftll_backend::BackendEventKind;
use ftll_opencode::mapper::Mapper;
use ftll_opencode::sse::SseDecoder;

fn kinds() -> Vec<BackendEventKind> {
    let raw = include_bytes!("../fixtures/permission-then-interrupt.sse");
    let mut decoder = SseDecoder::default();
    let mut mapper = Mapper::default();
    let mut out = Vec::new();
    for line in raw.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        for data in decoder
            .push(&[line, b"\n\n"].concat())
            .expect("fixture lines are small")
        {
            let event = serde_json::from_str(&data).expect("fixture lines are JSON");
            out.extend(mapper.map(&event).into_iter().map(|e| e.kind));
        }
    }
    out
}

#[test]
fn each_finished_step_reports_the_context_it_filled() {
    let usage: Vec<u64> = kinds()
        .iter()
        .filter_map(|k| match k {
            BackendEventKind::Usage { context_tokens } => Some(*context_tokens),
            _ => None,
        })
        .collect();
    // input + output + cache read + cache write of each `session.step.ended`.
    assert_eq!(usage, [3786 + 68 + 1280, 1221 + 6 + 4992]);
}
