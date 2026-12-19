//! The Code boards share a checkout and the same first question.
use super::{SCENE_EPOCH, connected, item, project, thread};
use crate::app::State;
use ftll_client::{Topic, Update};
use ftll_protocol::{
    ItemStatus, Run, RunStatus, Seq, ShellSnapshot, StreamItem, ThreadSnapshot, ThreadStatus, TurnItemBody,
};

pub fn idle(s: &mut State) {
    use ThreadStatus::*;
    connected(s);
    s.sidebar.clock = Some(SCENE_EPOCH);
    let mut current = thread("t-stream", "ftll", "Stream replies into the transcript", Idle);
    current.model = Some("openai/gpt-5.4".into());
    current.workspace = Some(Box::new(ftll_protocol::git::Workspace {
        path: "/Users/you/worktrees/first-token".into(),
        worktree: true,
        parked: None,
        repositories: vec![],
    }));
    let mut threads = vec![current.clone()];
    for (project, title, status, age) in [
        ("ftll", "Event log in SQLite", Idle, 12),
        ("ftll", "Split the protocol", Idle, 60),
        ("ftll", "Pair a new machine", NeedsApproval, 120),
        ("ftll", "Cache the file tree", Idle, 180),
        ("website", "Tighten landing page copy", Idle, 240),
        ("website", "Improve mobile nav", Idle, 360),
        ("website", "Fix the install link", Idle, 1440),
        ("rune", "Measure text on Metal", Running, 400),
        ("rune", "Caret on resize", Idle, 1441),
        ("rune", "Clip rounded corners", Idle, 2880),
    ] {
        let mut t = thread(title, project, title, status);
        t.updated_at -= age * 60_000;
        threads.push(t);
    }
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            seq: Seq(9),
            projects: ["ftll", "website", "rune"].map(|name| project(name, name)).into(),
            threads,
            default_runtime_mode: Default::default(),
            agents: vec![],
        }),
    });
    s.apply(Update::Link(ftll_client::LinkInfo {
        name: "This Mac".into(),
        software: None,
        route: None,
        rtt_ms: Some(4),
    }));
    s.selected = Some(current.id.clone());
    let mut git = crate::git::scenes::status("feat/first-token", true);
    git.unstaged = 0;
    git.untracked = 0;
    s.store.git.insert(current.id.clone(), git);
    let user = |text: &str| TurnItemBody::UserMessage {
        text: text.into(),
        attachments: vec![],
    };
    let answer = |text: &str| TurnItemBody::AssistantMessage {
        text: text.into(),
        streaming: false,
    };
    let tool = |name: &str, input| TurnItemBody::Tool {
        name: name.into(),
        input,
        output: None,
        images: vec![],
        metadata: Default::default(),
    };
    let bodies = [
        user("Where are streamed replies batched, and how often do they flush?"),
        tool("grep", serde_json::json!({"pattern":"Coalescer"})),
        tool(
            "read",
            serde_json::json!({"filePath":"native/crates/ftll-opencode/src/coalesce.rs"}),
        ),
        answer(
            "OpenCode batches text in ftll-opencode before it reaches the daemon. The event pump flushes every 33 ms, or about two frames at 60 Hz.",
        ),
        user("Does the first token have to wait too?"),
        answer(
            "Yes. The first token goes into the same buffer as the rest of the reply. If it arrives just after a flush, it can sit there for almost 33 ms.\n\n```rust\npub const FLUSH_EVERY: std::time::Duration =\n    std::time::Duration::from_millis(33);\n```",
        ),
    ];
    let items = bodies
        .into_iter()
        .enumerate()
        .map(|(i, body)| {
            let mut t = item(&format!("i{i}"), i as u64, ItemStatus::Completed, body);
            if i >= 4 {
                t.run = Some("r2".into());
            }
            t.started_at = Some(SCENE_EPOCH - if i < 4 { 68_000 } else { 4_000 });
            t
        })
        .collect();
    let runs = [("r1", 68_000, 8_000), ("r2", 4_000, 4_000)]
        .into_iter()
        .map(|(id, age, duration)| Run {
            login: None,
            id: id.into(),
            thread: current.id.clone(),
            status: RunStatus::Completed,
            started_at: SCENE_EPOCH - age,
            ended_at: Some(SCENE_EPOCH - age + duration),
        })
        .collect();
    s.apply(Update::Stream {
        topic: Topic::Thread(current.id.clone()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(9),
            thread: current,
            runs,
            items,
            log: None,
            queue: vec![],
            usage: None,
            session_from: None,
            undelivered: vec![],
        }),
    });
    s.composer
        .set_draft("Send the first token right away and keep batching the rest.");
}
