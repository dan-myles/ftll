//! The mapper against real OpenCode 2.4.6 streams of every part the transcript draws:
//! `tools-and-subagent.sse` (read, grep, edit, code-mode execute, webfetch and a subagent in a child
//! session) and `todos-shell-image.sse` (todowrite, a shell command, write, a failed read and an
//! image read), both on `opencode/big-pickle`.

use ftll_backend::{BackendEvent, BackendEventKind, SessionId};
use ftll_opencode::coalesce::Coalescer;
use ftll_opencode::mapper::{Mapper, ShellWatch};
use ftll_opencode::sse::SseDecoder;
use ftll_protocol::{ItemStatus, RunOutcome, TodoStatus, TurnItemBody};
use serde_json::{Value, json};

const PARENT: &str = "ses_da6cf5b2fffeYn3UYdRUV0k5TP";
const CHILD: &str = "ses_da6ceff0effe0U70MSI6veQu6w";

fn replay(raw: &[u8]) -> (Vec<BackendEvent>, Mapper) {
    let mut decoder = SseDecoder::default();
    let mut mapper = Mapper::default();
    let mut coalescer = Coalescer::default();
    let mut out = Vec::new();
    for line in raw.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        for data in decoder.push(&[line, b"\n\n"].concat()).unwrap() {
            let event: Value = serde_json::from_str(&data).expect("fixture lines are JSON");
            for mapped in mapper.map(&event) {
                out.extend(coalescer.push(mapped));
            }
        }
    }
    out.extend(coalescer.flush());
    (out, mapper)
}

fn tools() -> Vec<BackendEvent> {
    replay(include_bytes!("../fixtures/tools-and-subagent.sse")).0
}

fn todos() -> Vec<BackendEvent> {
    replay(include_bytes!("../fixtures/todos-shell-image.sse")).0
}

/// Each item's last state, in the order items first appeared: `(key, status, body, parent)`.
fn finals(events: &[BackendEvent]) -> Vec<(String, ItemStatus, TurnItemBody, Option<String>)> {
    let mut out: Vec<(String, ItemStatus, TurnItemBody, Option<String>)> = Vec::new();
    for event in events {
        if let BackendEventKind::Item {
            key,
            status,
            body,
            parent,
        } = &event.kind
        {
            match out.iter_mut().find(|(k, ..)| k == key) {
                Some(slot) => *slot = (key.clone(), *status, body.clone(), parent.clone()),
                None => out.push((key.clone(), *status, body.clone(), parent.clone())),
            }
        }
    }
    out
}

fn tool_named<'a>(
    items: &'a [(String, ItemStatus, TurnItemBody, Option<String>)],
    want: &str,
) -> Vec<&'a (String, ItemStatus, TurnItemBody, Option<String>)> {
    items
        .iter()
        .filter(|(_, _, body, _)| matches!(body, TurnItemBody::Tool { name, .. } if name == want))
        .collect()
}

#[test]
fn every_tool_call_ends_with_its_result() {
    let items = finals(&tools());
    let reads = tool_named(&items, "read");
    assert_eq!(reads.len(), 5, "four reads in the parent and one in the subagent");
    assert!(
        reads
            .iter()
            .all(|(_, status, ..)| *status == ItemStatus::Completed)
    );
    let (_, _, cargo, _) = reads[1];
    assert!(
        matches!(cargo, TurnItemBody::Tool { input, output: Some(out), .. }
            if input["limit"] == 5 && out.contains("1: [workspace]")),
        "got {cargo:?}"
    );
    let (_, _, grep, _) = tool_named(&items, "grep")[0];
    assert!(
        matches!(grep, TurnItemBody::Tool { input, output: Some(out), metadata, .. }
        if input["pattern"] == "println" && out.starts_with("Found 1 matches") && metadata["matches"] == 1)
    );
    let fetches = tool_named(&items, "webfetch");
    assert_eq!(fetches.len(), 2);
    assert!(
        matches!(&fetches[0].2, TurnItemBody::Tool { input, .. } if input["url"] == "https://example.com")
    );
}

#[test]
fn code_mode_reports_its_nested_calls() {
    let items = finals(&tools());
    let (_, status, body, _) = tool_named(&items, "execute")[1];
    assert_eq!(*status, ItemStatus::Completed);
    let TurnItemBody::Tool { input, metadata, .. } = body else {
        unreachable!()
    };
    assert!(input["code"].as_str().unwrap().contains("await search"));
    let calls = metadata["toolCalls"].as_array().expect("nested calls");
    assert_eq!(calls.len(), 5);
    assert!(calls.iter().all(|c| c["status"] == "completed"));
}

#[test]
fn an_edit_carries_opencode_s_patch() {
    let items = finals(&tools());
    let (_, status, body, _) = items
        .iter()
        .find(|(_, _, body, _)| matches!(body, TurnItemBody::FileChange { .. }))
        .expect("an edit");
    assert_eq!(*status, ItemStatus::Completed);
    let TurnItemBody::FileChange { path, diffs } = body else {
        unreachable!()
    };
    assert_eq!(path, "/work/proj/src/main.rs");
    assert_eq!(diffs.len(), 1);
    assert_eq!(diffs[0].path, "src/main.rs");
    assert_eq!((diffs[0].additions, diffs[0].deletions), (1, 1));
    assert!(diffs[0].patch.contains("+    println!(\"hello, world\");"));
}

#[test]
fn a_subagent_is_a_card_holding_its_child_session_s_work() {
    let events = tools();
    assert!(
        events.iter().all(|e| e.session.0 == PARENT),
        "the child's work is reported under the parent"
    );
    let items = finals(&events);
    let (card, status, body, parent) = items
        .iter()
        .find(|(_, _, body, _)| matches!(body, TurnItemBody::Subagent { .. }))
        .expect("a subagent card");
    assert_eq!(*parent, None);
    assert_eq!(
        *status,
        ItemStatus::Completed,
        "it closes when the child finishes"
    );
    let TurnItemBody::Subagent {
        session,
        agent,
        description,
        result,
        ..
    } = body
    else {
        unreachable!()
    };
    assert_eq!((session.as_str(), agent.as_str()), (CHILD, "explore"));
    assert_eq!(description, "Summarize README.md");
    assert!(
        result.as_deref().unwrap().contains("A demo project."),
        "got {result:?}"
    );

    let children: Vec<_> = items.iter().filter(|(.., p)| p.as_ref() == Some(card)).collect();
    assert!(
        children
            .iter()
            .any(|(_, _, body, _)| matches!(body, TurnItemBody::Tool { name, .. } if name == "read")),
        "the child's read is in the card"
    );
    assert!(
        children
            .iter()
            .any(|(_, _, body, _)| matches!(body, TurnItemBody::AssistantMessage { .. })),
        "and its reply"
    );
    assert!(
        children
            .iter()
            .all(|(key, ..)| key.starts_with(&format!("{CHILD}/")))
    );
    let finished = events
        .iter()
        .filter(|e| matches!(e.kind, BackendEventKind::RunFinished { .. }))
        .count();
    assert_eq!(
        finished, 3,
        "one per prompt; the child's run ending finishes none"
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(&e.kind, BackendEventKind::Renamed { title } if title.contains("README")))
    );
}

#[test]
fn each_run_reports_its_summed_usage() {
    let items = finals(&tools());
    let usage: Vec<_> = items
        .iter()
        .filter_map(|(key, _, body, _)| match body {
            TurnItemBody::Usage { usage } => Some((key, usage)),
            _ => None,
        })
        .collect();
    assert_eq!(usage.len(), 1, "one key; the daemon starts a new item per run");
    let (_, total) = usage[0];
    assert!(total.input > 0 && total.output > 0);
}

#[test]
fn todo_updates_replace_one_plan() {
    let items = finals(&todos());
    let plans: Vec<_> = items
        .iter()
        .filter_map(|(_, status, body, _)| match body {
            TurnItemBody::TodoList { todos } => Some((status, todos)),
            _ => None,
        })
        .collect();
    assert_eq!(plans.len(), 4, "one item per todowrite call");
    let (status, first) = plans[0];
    assert_eq!(*status, ItemStatus::Completed);
    assert_eq!(first[0].status, TodoStatus::InProgress);
    assert_eq!(first[1].status, TodoStatus::Pending);
    let (_, last) = plans[3];
    assert!(last.iter().all(|t| t.status == TodoStatus::Completed));
    assert!(last[1].content.contains("CHANGELOG.md"));
}

#[test]
fn a_shell_call_carries_output_and_exit_code() {
    let items = finals(&todos());
    let (_, status, body, _) = items
        .iter()
        .find(|(_, _, body, _)| matches!(body, TurnItemBody::CommandExecution { .. }))
        .expect("a shell call");
    assert_eq!(*status, ItemStatus::Completed);
    assert!(
        matches!(body, TurnItemBody::CommandExecution { command, output: Some(out), exit_code: Some(0) }
        if command == "ls -la && sleep 2 && echo done" && out.ends_with("done\n"))
    );
}

#[test]
fn a_new_file_shows_as_an_all_added_patch() {
    let items = finals(&todos());
    let (_, _, body, _) = items
        .iter()
        .find(|(_, _, body, _)| matches!(body, TurnItemBody::FileChange { .. }))
        .expect("a write");
    let TurnItemBody::FileChange { path, diffs } = body else {
        unreachable!()
    };
    assert_eq!(path, "/work/proj/CHANGELOG.md");
    assert_eq!((diffs[0].additions, diffs[0].deletions), (3, 0));
    assert!(diffs[0].patch.starts_with("--- /dev/null\n"));
    assert!(diffs[0].patch.contains("+# Changelog\n"));
}

#[test]
fn a_failed_read_says_why() {
    let items = finals(&todos());
    let failed: Vec<_> = items
        .iter()
        .filter(|(_, status, ..)| *status == ItemStatus::Failed)
        .collect();
    assert_eq!(failed.len(), 1);
    assert!(
        matches!(&failed[0].2, TurnItemBody::Tool { name, output: Some(out), .. }
        if name == "read" && out == "File not found: /work/proj/missing.txt")
    );
}

#[test]
fn an_image_read_carries_the_image() {
    let items = finals(&todos());
    let image = items
        .iter()
        .find_map(|(_, _, body, _)| match body {
            TurnItemBody::Tool { images, .. } if !images.is_empty() => Some(&images[0]),
            _ => None,
        })
        .expect("the logo");
    assert_eq!(image.mime, "image/png");
    assert!(image.uri.starts_with("data:image/png;base64,iVBORw0KGgo"));
}

#[test]
fn a_running_shell_is_watched_and_its_output_streams_into_the_command() {
    let mut mapper = Mapper::default();
    let event =
        |kind: &str, data: Value| json!({"type": kind, "location": {"directory": "/work"}, "data": data});
    let session = json!("ses_1");
    for (kind, data) in [
        (
            "session.tool.input.started",
            json!({"sessionID": session, "id": "c1", "name": "shell"}),
        ),
        (
            "session.tool.called",
            json!({"sessionID": session, "id": "c1", "input": {"command": "make"}}),
        ),
        (
            "shell.created",
            json!({"info": {"id": "sh_1", "metadata": {"sessionID": session, "callID": "c1"}}}),
        ),
    ] {
        mapper.map(&event(kind, data));
    }
    assert_eq!(
        mapper.take_shell_watches(),
        [ShellWatch {
            shell: "sh_1".into(),
            directory: Some("/work".into())
        }]
    );
    let delta = mapper.shell_output("sh_1", "building\n");
    assert!(
        matches!(&delta[..], [BackendEvent { kind: BackendEventKind::TextDelta { key, text }, .. }]
        if key == "tool:c1" && text == "building\n")
    );
    mapper.map(&event("shell.exited", json!({"id": "sh_1", "exit": 0})));
    assert_eq!(mapper.take_finished_shells(), ["sh_1"]);
    assert!(mapper.shell_output("sh_1", "late").is_empty());
}

#[test]
fn compaction_and_retries_become_items_and_a_failed_run_says_why() {
    let mut mapper = Mapper::default();
    let event = |kind: &str, data: Value| json!({"type": kind, "id": "e1", "data": data});
    let started = mapper.map(&event(
        "session.compaction.started",
        json!({"sessionID": "s", "reason": "auto", "inputID": "m"}),
    ));
    assert!(
        matches!(&started[0].kind, BackendEventKind::Item { status: ItemStatus::Running, body: TurnItemBody::Compaction { reason, summary: None }, .. } if reason == "auto")
    );
    let ended = mapper.map(&event(
        "session.compaction.ended",
        json!({"sessionID": "s", "reason": "auto", "text": "We fixed the build."}),
    ));
    assert!(
        matches!(&ended[0].kind, BackendEventKind::Item { key, status: ItemStatus::Completed, body: TurnItemBody::Compaction { summary: Some(s), .. }, .. }
        if key == "compaction" && s == "We fixed the build.")
    );
    let retry = mapper.map(&event(
        "session.retry.scheduled",
        json!({"sessionID": "s", "assistantMessageID": "m", "attempt": 2, "at": 0, "error": {"type": "x", "message": "rate limited"}}),
    ));
    assert!(
        matches!(&retry[0].kind, BackendEventKind::Item { body: TurnItemBody::SystemNotice { message }, .. }
        if message == "Retrying (attempt 2): rate limited")
    );
    let failed = mapper.map(&event(
        "session.execution.failed",
        json!({"sessionID": "s", "error": {"type": "x", "message": "no credits"}}),
    ));
    assert_eq!(
        failed[0].kind,
        BackendEventKind::RunFinished {
            outcome: RunOutcome::Failed {
                message: "no credits".into()
            }
        }
    );
}

fn ev(kind: &str, data: Value) -> Value {
    json!({ "type": kind, "data": data })
}

/// Opens a subagent call `call` in `session` described as `description`.
fn open_card(mapper: &mut Mapper, session: &str, call: &str, description: &str) {
    mapper.map(&ev(
        "session.tool.input.started",
        json!({"sessionID": session, "id": call, "name": "subagent"}),
    ));
    mapper.map(&ev(
        "session.tool.called",
        json!({"sessionID": session, "id": call, "input": {"description": description, "prompt": "go"}}),
    ));
}

/// The parent key the child's first reply is reported with, and the session it is reported under.
fn child_reply(mapper: &mut Mapper, child: &str) -> Vec<(String, Option<String>)> {
    mapper
        .map(&ev(
            "session.text.started",
            json!({"sessionID": child, "assistantMessageID": "m", "ordinal": 0}),
        ))
        .into_iter()
        .filter_map(|e| match e.kind {
            BackendEventKind::Item { parent, .. } => Some((e.session.0, parent)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_child_never_binds_to_another_root_session_s_card() {
    let mut mapper = Mapper::default();
    open_card(&mut mapper, "B", "b", "review");
    mapper.map(&ev(
        "session.created",
        json!({"sessionID": "childA", "parentID": "A", "title": "review"}),
    ));
    let got = child_reply(&mut mapper, "childA");
    assert!(
        got.iter().all(|(_, parent)| parent.as_deref() != Some("tool:b")),
        "A's child bound to B's card: {got:?}"
    );
}

#[test]
fn an_ambiguous_child_waits_for_its_call_to_name_it() {
    let mut mapper = Mapper::default();
    open_card(&mut mapper, "A", "one", "first");
    open_card(&mut mapper, "A", "two", "second");
    mapper.map(&ev(
        "session.created",
        json!({"sessionID": "child", "parentID": "A", "title": "unrelated"}),
    ));
    mapper.map(&ev(
        "session.tool.progress",
        json!({"sessionID": "A", "id": "two", "metadata": {"sessionID": "child", "status": "running"}}),
    ));
    assert_eq!(
        child_reply(&mut mapper, "child"),
        [("A".to_owned(), Some("tool:two".to_owned()))]
    );
}

fn shell_started(mapper: &mut Mapper, session: &str) {
    mapper.map(&ev(
        "session.tool.input.started",
        json!({"sessionID": session, "id": "cmd", "name": "shell"}),
    ));
    mapper.map(&ev(
        "shell.created",
        json!({"info": {"id": "sh", "metadata": {"sessionID": session, "callID": "cmd"}}}),
    ));
    assert_eq!(mapper.take_shell_watches().len(), 1);
}

#[test]
fn an_interrupted_run_stops_reading_its_shells() {
    let mut mapper = Mapper::default();
    shell_started(&mut mapper, "s");
    mapper.map(&ev(
        "session.execution.interrupted",
        json!({"sessionID": "s", "reason": "user"}),
    ));
    assert_eq!(mapper.take_finished_shells(), ["sh"]);
    assert!(mapper.shell_output("sh", "late output").is_empty());
}

#[test]
fn a_finished_command_stops_reading_its_shell_even_without_shell_exited() {
    let mut mapper = Mapper::default();
    shell_started(&mut mapper, "s");
    mapper.map(&ev(
        "session.tool.success",
        json!({"sessionID": "s", "id": "cmd", "content": [{"type": "text", "text": "done"}], "metadata": {"exit": 0}}),
    ));
    assert_eq!(mapper.take_finished_shells(), ["sh"]);
}

#[test]
fn a_command_recovery_found_finished_stops_its_shell() {
    let mut mapper = Mapper::default();
    shell_started(&mut mapper, "s");
    let messages = [
        json!({"id": "m", "type": "assistant", "time": {"created": 1, "completed": 2}, "content": [
            {"type": "tool", "id": "cmd", "name": "shell",
             "state": {"status": "completed", "input": {"command": "make"},
                       "content": [{"type": "text", "text": "ok"}], "metadata": {"exit": 0}}}
        ]}),
        json!({"id": "u", "type": "user", "text": "go"}),
    ];
    let still_running = ftll_opencode::mapper::recover(&messages, &[], true);
    mapper.recovered(&SessionId("s".into()), &still_running);
    assert_eq!(mapper.take_finished_shells(), ["sh"]);
}
