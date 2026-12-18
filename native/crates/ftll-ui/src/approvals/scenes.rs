//! Scenes for approvals, questions and the mode picker, folded from the updates a daemon sends.

use ftll_client::{Topic, Update};
use ftll_protocol::{
    Answers, ApprovalDecision, ApprovalId, ApprovalKind, ItemStatus, PermissionGrant, Question,
    QuestionOption, Run, RunStatus, RuntimeMode, Seq, StreamItem, Thread, ThreadSnapshot, ThreadStatus,
    TurnItem, TurnItemBody,
};

use crate::app::State;
use crate::scenes;

pub const THREAD: &str = "t-sqlite";

fn item(id: &str, ordinal: u64, status: ItemStatus, body: TurnItemBody) -> TurnItem {
    TurnItem {
        started_at: None,
        ended_at: None,
        parent: None,
        id: id.into(),
        thread: THREAD.into(),
        run: Some("r1".into()),
        ordinal,
        status,
        body,
    }
}

fn open(s: &mut State, status: ThreadStatus, mut items: Vec<TurnItem>) {
    scenes::projects(s);
    s.selected = Some(THREAD.into());
    let mut thread: Thread = s
        .store
        .shell
        .thread(&THREAD.into())
        .cloned()
        .expect("the projects scene has it");
    thread.status = status;
    let mut all = vec![item(
        "u1",
        0,
        ItemStatus::Completed,
        TurnItemBody::UserMessage {
            text: "Move the event log to WAL mode, then push the branch.".into(),
            attachments: Vec::new(),
        },
    )];
    all.append(&mut items);
    s.apply(Update::Stream {
        topic: Topic::Thread(THREAD.into()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(9),
            log: None,
            thread,
            runs: vec![Run {
                login: None,
                id: "r1".into(),
                thread: THREAD.into(),
                status: if status.is_running() {
                    RunStatus::Running
                } else {
                    RunStatus::Completed
                },
                started_at: 0,
                ended_at: None,
            }],
            items: all,
            queue: Default::default(),
            session_from: Default::default(),
            undelivered: Default::default(),
            usage: Default::default(),
        }),
    });
}

pub fn command_body(decision: Option<ApprovalDecision>) -> TurnItemBody {
    TurnItemBody::ApprovalRequest {
        approval: "per_push".into(),
        action: "shell".into(),
        resources: vec!["git push -u origin feat/wal".into()],
        decision,
        kind: ApprovalKind::Command,
        always: vec!["git push *".into()],
        diff: None,
        reason: None,
        subagent: None,
    }
}

const DIFF: &str = r#"Index: apps/daemon/src/store/mod.rs
===================================================================
--- apps/daemon/src/store/mod.rs
+++ apps/daemon/src/store/mod.rs
@@ -64,4 +64,5 @@
     fn init(mut conn: Connection) -> Result<Self> {
-        conn.pragma_update(None, "journal_mode", "DELETE")?;
+        conn.pragma_update(None, "journal_mode", "WAL")?;
+        conn.pragma_update(None, "synchronous", "NORMAL")?;
         conn.pragma_update(None, "foreign_keys", "ON")?;
         migrations::migrate(&mut conn)?;
Index: apps/daemon/src/store/checkpoint.rs
===================================================================
--- /dev/null
+++ apps/daemon/src/store/checkpoint.rs
@@ -0,0 +1,16 @@
+//! Folds the write-ahead log back into the database at startup.
+
+use rusqlite::Connection;
+/// Checkpoints the WAL so it doesn't grow across restarts.
+pub fn on_start(conn: &Connection) -> rusqlite::Result<()> {
+    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
+}
+
+#[cfg(test)]
+mod tests {
+    #[test]
+    fn a_fresh_database_checkpoints() {
+        let conn = rusqlite::Connection::open_in_memory().unwrap();
+        super::on_start(&conn).unwrap();
+    }
+}
"#;

pub fn edit_body(decision: Option<ApprovalDecision>) -> TurnItemBody {
    TurnItemBody::ApprovalRequest {
        approval: "per_wal".into(),
        action: "edit".into(),
        resources: vec!["apps/daemon/src/store/mod.rs".into()],
        decision,
        kind: ApprovalKind::FileEdit,
        always: vec!["*".into()],
        diff: Some(DIFF.into()),
        reason: None,
        subagent: Some("general".into()),
    }
}

fn option(label: &str, description: &str) -> QuestionOption {
    QuestionOption {
        value: label.into(),
        label: label.into(),
        description: Some(description.into()),
    }
}

pub fn question_body(answers: Option<Answers>) -> TurnItemBody {
    TurnItemBody::UserInputRequest {
        request: "frm_sync".into(),
        title: "Questions".into(),
        questions: vec![
            Question {
                key: "q0".into(),
                header: "Durability".into(),
                question: "How durable should commits be?".into(),
                options: vec![
                    option(
                        "NORMAL (Recommended)",
                        "Fast; a power cut may lose the last commit",
                    ),
                    option("FULL", "Every commit reaches the disk"),
                ],
                multiple: false,
                custom: true,
                required: true,
            },
            Question {
                key: "q1".into(),
                header: "Also".into(),
                question: "Anything else to change while I'm in there?".into(),
                options: vec![
                    option("Checkpoint on start", "Fold the WAL back in at startup"),
                    option("Busy timeout", "Wait instead of failing on a locked database"),
                ],
                multiple: true,
                custom: false,
                required: false,
            },
        ],
        answers,
        subagent: None,
    }
}

pub fn approval_command(s: &mut State) {
    let items = vec![
        item(
            "c1",
            1,
            ItemStatus::Completed,
            TurnItemBody::CommandExecution {
                command: "cargo test -p ftll-daemon".into(),
                output: Some("test result: ok. 16 passed".into()),
                exit_code: Some(0),
            },
        ),
        item("a1", 2, ItemStatus::Running, command_body(None)),
    ];
    open(s, ThreadStatus::NeedsApproval, items);
}

pub fn approval_offline(s: &mut State) {
    approval_command(s);
    s.apply(Update::Disconnected {
        reason: "Connection lost".into(),
    });
    s.sidebar.clock = Some(s.sidebar.now() + crate::connection::OFFLINE_AFTER);
}

pub fn approval_edit(s: &mut State) {
    open(
        s,
        ThreadStatus::NeedsApproval,
        vec![item("a1", 1, ItemStatus::Running, edit_body(None))],
    );
}

pub fn question(s: &mut State) {
    open(
        s,
        ThreadStatus::NeedsInput,
        vec![item("q1", 1, ItemStatus::Running, question_body(None))],
    );
    let TurnItemBody::UserInputRequest { questions, .. } = question_body(None) else {
        unreachable!()
    };
    s.pick(&"frm_sync".into(), &questions[1], "Busy timeout");
}

// Agent questions (U6)
/// The question with a screenshot and a log attached to its typed answer.
pub fn question_files(s: &mut State) {
    question(s);
    let request: ApprovalId = "frm_sync".into();
    let question = s.questions(&request).unwrap()[0].clone();
    s.typed_answer(&request, &question).text = "FULL, see the trace".into();
    let draft = s.approvals.drafts.entry(request).or_default();
    let files = draft.files.entry("q0".into()).or_default();
    files.push(crate::composer::Pending::bytes(
        901,
        "wal-trace.png".into(),
        "image/png".into(),
        vec![0u8; 48 * 1024],
    ));
    files.push(crate::composer::Pending::bytes(
        902,
        "fsync-timings.log".into(),
        "text/plain".into(),
        vec![b'x'; 3 * 1024],
    ));
}

/// One question as `ftll_ask_user` asks it: the question alone, a few plain options, and room to
/// write your own.
pub fn question_single(s: &mut State) {
    let body = TurnItemBody::UserInputRequest {
        request: "ask_1".into(),
        title: "Question".into(),
        questions: vec![Question {
            key: "q0".into(),
            header: "Which branch should the release notes go on?".into(),
            question: "Which branch should the release notes go on?".into(),
            options: ["main", "release/0.4", "A new branch"]
                .into_iter()
                .map(|o| QuestionOption {
                    value: o.into(),
                    label: o.into(),
                    description: None,
                })
                .collect(),
            multiple: false,
            custom: true,
            required: true,
        }],
        answers: None,
        subagent: None,
    };
    open(
        s,
        ThreadStatus::NeedsInput,
        vec![item("q1", 1, ItemStatus::Running, body)],
    );
}

pub fn resolved(s: &mut State) {
    let answers = Answers::from([
        ("q0".to_owned(), vec!["NORMAL (Recommended)".to_owned()]),
        ("q1".to_owned(), vec!["Busy timeout".to_owned()]),
    ]);
    let expired = TurnItemBody::ApprovalRequest {
        approval: "per_rm".into(),
        action: "shell".into(),
        resources: vec!["rm -rf target".into()],
        decision: None,
        kind: ApprovalKind::Command,
        always: vec!["rm *".into()],
        diff: None,
        reason: None,
        subagent: None,
    };
    let items = vec![
        item("r1", 1, ItemStatus::Completed, question_body(Some(answers))),
        item(
            "r2",
            2,
            ItemStatus::Completed,
            edit_body(Some(ApprovalDecision::Always)),
        ),
        item(
            "r3",
            3,
            ItemStatus::Completed,
            command_body(Some(ApprovalDecision::Once)),
        ),
        item(
            "r4",
            4,
            ItemStatus::Completed,
            TurnItemBody::ApprovalRequest {
                approval: "per_force".into(),
                action: "shell".into(),
                resources: vec!["git push --force".into()],
                decision: Some(ApprovalDecision::Reject),
                kind: ApprovalKind::Command,
                always: vec![],
                diff: None,
                reason: None,
                subagent: None,
            },
        ),
        item("r5", 5, ItemStatus::Failed, expired),
    ];
    open(s, ThreadStatus::Idle, items);
}

pub fn mode_picker(s: &mut State) {
    approval_command(s);
    let project = s.store.shell.thread(&THREAD.into()).map(|t| t.project.clone());
    if let Some(known) = s
        .store
        .shell
        .projects
        .iter_mut()
        .find(|p| Some(&p.id) == project.as_ref())
    {
        known.trust = ftll_protocol::ProjectTrust::Trusted;
    }
    if let Some(view) = s.store.threads.get_mut(&THREAD.into()) {
        view.thread.runtime_mode = RuntimeMode::AutoAcceptEdits;
        view.thread.grants = vec![
            PermissionGrant {
                action: "shell".into(),
                pattern: "git push *".into(),
            },
            PermissionGrant {
                action: "shell".into(),
                pattern: "cargo test *".into(),
            },
        ];
    }
    s.approvals.picker_open = true;
}

pub fn approval_edit_expanded(s: &mut State) {
    approval_edit(s);
    s.toggle_diff(&"per_wal".into());
}

pub fn trust(s: &mut State) {
    approval_command(s);
    s.approvals.trust = Some(super::trust::Ask {
        prompt: None,
        message: "This folder has its own OpenCode config (/Users/you/src/ftll/opencode.json), which can run plugins, MCP servers and formatter commands. FTLL's modes cover the agent's tool actions, not what this config runs.".into(),
        retry: ftll_protocol::Command::MessageSend {
            thread: THREAD.into(),
            text: "Push the branch.".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        },
    });
}

/// Motion (A1): the agent asks to run a command while the thread works. The approval card
/// arrives into the dock, its amber brackets with it, as the thread starts waiting on you.
pub fn approval_arrives(s: &mut State) {
    use crate::motion::{Feed, Step, event};
    use ftll_client::Topic;
    use ftll_protocol::Event;
    let done = item(
        "c1",
        1,
        ItemStatus::Completed,
        TurnItemBody::CommandExecution {
            command: "cargo test -p ftll-daemon".into(),
            output: Some("test result: ok. 16 passed".into()),
            exit_code: Some(0),
        },
    );
    open(s, ThreadStatus::Running, vec![done]);
    let asked = item("a1", 2, ItemStatus::Running, command_body(None));
    s.motion.play(Feed::new(vec![
        (
            0.4,
            Step::update(event(
                Topic::Thread(THREAD.into()),
                20,
                Event::ItemUpserted { item: asked },
            )),
        ),
        // The commander sends a thread's status to the shell and to the thread's own topic.
        (
            0.4,
            Step::update(event(
                Topic::Shell,
                21,
                Event::ThreadStatusChanged {
                    activity: None,
                    thread: THREAD.into(),
                    status: ThreadStatus::NeedsApproval,
                },
            )),
        ),
        (
            0.4,
            Step::update(event(
                Topic::Thread(THREAD.into()),
                21,
                Event::ThreadStatusChanged {
                    activity: None,
                    thread: THREAD.into(),
                    status: ThreadStatus::NeedsApproval,
                },
            )),
        ),
    ]));
}
