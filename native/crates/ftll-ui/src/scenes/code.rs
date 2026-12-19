//! The Code boards share a checkout and the same first question.
use super::{SCENE_EPOCH, connected, item, project, thread};
use crate::app::State;
use ftll_client::{Topic, Update};
use ftll_protocol::{
    ItemStatus, Run, RunStatus, Seq, ShellSnapshot, StreamItem, ThreadSnapshot, ThreadStatus, TurnItemBody,
};

pub fn idle(s: &mut State) {
    conversation(s, ThreadStatus::Idle);
}

pub fn streaming(s: &mut State) {
    conversation(s, ThreadStatus::Running);
}

pub fn approval(s: &mut State) {
    conversation(s, ThreadStatus::NeedsApproval);
}

fn conversation(s: &mut State, status: ThreadStatus) {
    use ThreadStatus::*;
    let running = status != Idle;
    connected(s);
    s.speech.sink = Some(std::sync::Arc::new(crate::speech::Recorder::default()));
    s.sidebar.clock = Some(SCENE_EPOCH);
    let mut current = thread("t-stream", "ftll", "Stream replies into the transcript", status);
    current.runtime_mode = ftll_protocol::RuntimeMode::AutoAcceptEdits;
    current.machine = Some("This Mac".into());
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
    git.workspace = current.workspace.as_ref().unwrap().path.clone();
    git.unstaged = u32::from(running);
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
        metadata: if name == "grep" {
            serde_json::json!({"matches":4})
        } else {
            Default::default()
        },
    };
    let mut bodies = vec![
        user("Where are streamed replies batched, and how often do they flush?"),
        tool("grep", serde_json::json!({"pattern":"Coalescer"})),
        tool(
            "read",
            serde_json::json!({"filePath":"native/crates/ftll-opencode/src/coalesce.rs"}),
        ),
        answer(
            "OpenCode batches text in ftll-opencode before it reaches the daemon. The event pump flushes every 33 ms, or about two frames at 60 Hz.",
        ),
    ];
    let followup = "Send the first token right away and keep batching the rest.";
    if status == NeedsApproval {
        bodies.extend([
            user(followup),
            super::hill::patch(
                "native/crates/ftll-opencode/src/coalesce.rs",
                &[("+", "    if self.first { self.flush(); }")],
                1,
                0,
            ),
            answer("I added two tests. I need permission to run them on this Mac."),
            TurnItemBody::ApprovalRequest {
                approval: "per_test".into(),
                action: "shell".into(),
                resources: vec!["cargo test -p ftll-opencode coalesce".into()],
                decision: None,
                kind: ftll_protocol::ApprovalKind::Command,
                always: vec!["cargo test *".into()],
                diff: None,
                reason: None,
                subagent: None,
            },
        ]);
    } else if running {
        bodies.extend([
            user(followup),
            answer("I’ll send the first text delta of each run immediately and keep the 33 ms timer for later ones."),
            tool("read",serde_json::json!({"filePath":"native/crates/ftll-opencode/src/session.rs","offset":1140,"limit":59})),
            super::hill::patch("native/crates/ftll-opencode/src/coalesce.rs", &[("+","    if self.first { self.flush(); }")],1,0),
            TurnItemBody::AssistantMessage { text: "I’m checking where the run ends so the next reply".into(), streaming:true },
        ]);
    } else {
        bodies.extend([
        user("Does the first token have to wait too?"),
        answer(
            "Yes. The first token goes into the same buffer as the rest of the reply. If it arrives just after a flush, it can sit there for almost 33 ms.\n\n```rust\npub const FLUSH_EVERY: std::time::Duration =\n    std::time::Duration::from_millis(33);\n```",
        ),
        ]);
    }
    let age = if running { 14_000 } else { 4_000 };
    let items = bodies
        .into_iter()
        .enumerate()
        .map(|(i, body)| {
            let state = if matches!(
                body,
                TurnItemBody::AssistantMessage { streaming: true, .. } | TurnItemBody::ApprovalRequest { .. }
            ) {
                ItemStatus::Running
            } else {
                ItemStatus::Completed
            };
            let mut t = item(&format!("i{i}"), i as u64, state, body);
            if i >= 4 {
                t.run = Some("r2".into());
            }
            t.started_at = Some(SCENE_EPOCH - if i < 4 { 68_000 } else { age });
            t
        })
        .collect();
    let runs = [("r1", 68_000, 8_000), ("r2", age, age)]
        .into_iter()
        .map(|(id, age, duration)| Run {
            login: None,
            id: id.into(),
            thread: current.id.clone(),
            status: if running && id == "r2" {
                RunStatus::Running
            } else {
                RunStatus::Completed
            },
            started_at: SCENE_EPOCH - age,
            ended_at: (!running || id == "r1").then_some(SCENE_EPOCH - age + duration),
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
    crate::composer::scenes::code_account(s);
    if running {
        crate::git::scenes::working_tree(
            s,
            "diff --git a/coalesce.rs b/coalesce.rs\n--- a/coalesce.rs\n+++ b/coalesce.rs\n@@ -12,0 +12,1 @@\n+    if self.first { self.flush(); }\n",
        );
    } else {
        s.composer.set_draft(followup);
    }
}

const EDITS: &str = r#"diff --git a/native/crates/ftll-opencode/src/coalesce.rs b/native/crates/ftll-opencode/src/coalesce.rs
--- a/native/crates/ftll-opencode/src/coalesce.rs
+++ b/native/crates/ftll-opencode/src/coalesce.rs
@@ -14,4 +14,5 @@
 #[derive(Debug, Default)]
 pub struct Coalescer {
     pending: Vec<BackendEvent>,
+    started: HashSet<RunId>,
 }
@@ -37,5 +38,9 @@ impl Coalescer
     match event {
         (BackendEventKind::TextDelta { .. }, None) => {
-            self.pending.push(event);
-            Vec::new()
+            if self.first_text(&event) {
+                vec![event]
+            } else {
+                self.pending.push(event);
+                Vec::new()
+            }
         }
@@ -45,1 +50,5 @@ impl Coalescer
     }
+    fn first_text(&mut self, event: &BackendEvent) -> bool {
+        event.run.clone()
+            .is_some_and(|id| self.started.insert(id))
+    }
diff --git a/native/crates/ftll-opencode/src/session.rs b/native/crates/ftll-opencode/src/session.rs
--- a/native/crates/ftll-opencode/src/session.rs
+++ b/native/crates/ftll-opencode/src/session.rs
@@ -1140,3 +1140,5 @@
     fn finish(&mut self, run: &RunId) {
-        self.flush()
+        self.flush();
+        self.coalescer.finish(run);
+        self.notify(run);
     }
"#;

/// A later turn in the same checkout as the first three boards.
pub(crate) fn completed(s: &mut State, seconds: i64, bodies: Vec<TurnItemBody>) {
    history(s, vec![(seconds, seconds, bodies)]);
}

pub(crate) fn history(s: &mut State, turns: Vec<(i64, i64, Vec<TurnItemBody>)>) {
    idle(s);
    let thread = s.current_thread().unwrap().clone();
    let mut items = Vec::new();
    let mut runs = Vec::new();
    for (index, (age, seconds, bodies)) in turns.into_iter().enumerate() {
        let started_at = SCENE_EPOCH - age * 1000;
        let run = Run {
            id: format!("r{}", index + 1).as_str().into(),
            thread: thread.id.clone(),
            login: None,
            status: RunStatus::Completed,
            started_at,
            ended_at: Some(started_at + seconds * 1000),
        };
        for body in bodies {
            let i = items.len();
            let mut message = item(&format!("later-{i}"), i as u64, ItemStatus::Completed, body);
            message.started_at = Some(started_at);
            message.run = Some(run.id.clone());
            items.push(message);
        }
        runs.push(run);
    }
    s.apply(Update::Stream {
        topic: Topic::Thread(thread.id.clone()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(11),
            thread,
            runs,
            items,
            log: None,
            queue: vec![],
            usage: None,
            session_from: None,
            undelivered: vec![],
        }),
    });
    crate::composer::scenes::code_account(s);
    s.composer.set_draft("");
}

pub fn changes(s: &mut State) {
    use crate::thread::scenes::{command, reply, tool, user};
    let diffs: Vec<_> = crate::git::scenes::files(EDITS)
        .into_iter()
        .map(|file| ftll_protocol::FilePatch {
            path: file.path,
            patch: file.patch.unwrap(),
            additions: file.additions,
            deletions: file.deletions,
        })
        .collect();
    completed(
        s,
        32,
        vec![
            user("Send the first token right away and keep batching the rest."),
            tool(
                "read",
                serde_json::json!({"filePath":"session.rs"}),
                "fn finish(&mut self, run: &RunId)",
            ),
            TurnItemBody::FileChange {
                path: diffs[0].path.clone(),
                diffs,
            },
            command(
                "cargo test -p ftll-opencode coalesce",
                "test result: ok. 5 passed; 0 failed; 0 ignored; 110 filtered out",
                Some(0),
            ),
            reply(
                "The first token of each run now goes straight to the transcript. Later tokens still flush every 33 ms.\n\nI added tests for the first token and for the ones that follow. All five coalescer tests passed.",
            ),
        ],
    );
    changes_in_checkout(s);
    s.git.open = true;
    s.git.tab = crate::git::Tab::Diff;
}

pub(crate) fn changes_in_checkout(s: &mut State) {
    let id = s.selected.clone().unwrap();
    s.store.git.get_mut(&id).unwrap().unstaged = 2;
    s.git.actions.forge.insert(
        id,
        ftll_protocol::git::Forge::Ready {
            login: Some("you".into()),
        },
    );
    crate::git::scenes::working_tree(s, EDITS);
}

pub fn pull_request(s: &mut State) {
    use crate::thread::scenes::{command, reply, user};
    history(
        s,
        vec![
            (
                381,
                18,
                vec![
                    user("Push the branch and open a pull request.\nLet me know when it’s ready to merge."),
                    command("git push -u origin feat/first-token", "Branch pushed", Some(0)),
                    command("gh pr create", "https://github.com/you/ftll/pull/128", Some(0)),
                    reply(
                        "I opened #128 against main. I’ll watch the checks and let you know if anything needs attention.",
                    ),
                ],
            ),
            (
                3,
                3,
                vec![reply(
                    "All three checks passed and the review is approved. The branch is up to date with main.",
                )],
            ),
        ],
    );
    crate::git::actions_scenes::ready_to_merge(s, crate::git::scenes::files(EDITS));
}

pub fn narrow(s: &mut State) {
    changes(s);
    s.git.open = false;
    s.toggle("tool-later-3");
}
