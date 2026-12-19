//! The composer's scenes: idle with a model, typing with the `@` popover, the model picker, the
//! queue while the agent works, and attachments.

use std::sync::Arc;

use ftll_client::{Topic, Update};
use ftll_protocol::{
    AttachmentMeta, FileMatch, ItemStatus, ModelInfo, QueuedMessage, Run, RunStatus, Seq, StreamItem,
    ThreadSnapshot, ThreadStatus, TurnItem, TurnItemBody, Usage,
};
use rune::TextEdit;

use super::{Models, Pending, Picker, Popover};
use crate::app::State;
use crate::scenes;

fn model(id: &str, name: &str, variants: &[&str], context: u64) -> ModelInfo {
    ModelInfo {
        id: format!("opencode/{id}"),
        name: name.into(),
        provider: "opencode".into(),
        provider_name: "OpenCode".into(),
        variants: variants.iter().map(|v| (*v).into()).collect(),
        context: Some(context),
        images: !variants.is_empty(),
    }
}

/// The `t-sqlite` thread open, with one exchange behind it and OpenCode's free models loaded.
fn open(s: &mut State, status: ThreadStatus) {
    exchange(s, status);
    let png = crate::thread::scenes::header_png(false);
    s.transcript
        .set_image_cache(rune::ImageCache::new(Arc::new(|| {})));
    s.transcript.images.sent_arrived(&"u1".into(), 1, Ok(png.into()));
    s.transcript.images.wait();
    s.transcript.images.poll();
}

pub fn image_loading(s: &mut State) {
    exchange(s, ThreadStatus::Idle);
}

pub fn image_missing(s: &mut State) {
    image_loading(s);
    s.transcript
        .images
        .sent_arrived(&"u1".into(), 1, Err(ftll_protocol::ErrorCode::NotFound));
}

fn exchange(s: &mut State, status: ThreadStatus) {
    scenes::projects(s);
    s.selected = Some("t-sqlite".into());
    let item = |id: &str, ordinal, body| TurnItem {
        id: id.into(),
        thread: "t-sqlite".into(),
        run: Some("r1".into()),
        ordinal,
        status: ItemStatus::Completed,
        body,
        parent: None,
        started_at: None,
        ended_at: None,
    };
    let mut thread = scenes::thread("t-sqlite", "p-ftll", "Event log in SQLite", status);
    thread.model = Some("opencode/deepseek-v4.1-flash-free".into());
    thread.variant = Some("high".into());
    s.apply(Update::Stream {
        topic: Topic::Thread("t-sqlite".into()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(9),
            thread,
            runs: vec![Run {
                login: None,
                id: "r1".into(),
                thread: "t-sqlite".into(),
                status: if status == ThreadStatus::Running {
                    RunStatus::Running
                } else {
                    RunStatus::Completed
                },
                started_at: 0,
                ended_at: None,
            }],
            items: vec![
                item(
                    "u1",
                    0,
                    TurnItemBody::UserMessage {
                        text: "Where does the daemon write events?".into(),
                        attachments: vec![
                            AttachmentMeta {
                                name: "apps/daemon/src/store/mod.rs".into(),
                                kind: ftll_protocol::AttachmentKind::File,
                                size: Some(4210),
                                mime: Some("text/plain".into()),
                            },
                            AttachmentMeta {
                                name: "schema.png".into(),
                                kind: ftll_protocol::AttachmentKind::Image,
                                size: Some(48_120),
                                mime: Some("image/png".into()),
                            },
                        ],
                    },
                ),
                item(
                    "a1",
                    1,
                    TurnItemBody::AssistantMessage {
                        text: "`Store::append` writes each batch in one SQLite transaction.".into(),
                        streaming: status == ThreadStatus::Running,
                    },
                ),
            ],
            queue: Vec::new(),
            usage: Some(Usage {
                context_tokens: 48_200,
                context_window: None,
            }),
            session_from: None,
            undelivered: Vec::new(),
            log: None,
        }),
    });
    s.composer.models.insert(
        "p-ftll".into(),
        Models {
            models: vec![
                model("big-pickle", "Big Pickle", &[], 200_000),
                model(
                    "deepseek-v4.1-flash-free",
                    "DeepSeek V4.1 Flash Free",
                    &["low", "high", "max"],
                    200_000,
                ),
                model(
                    "muse-ember-1.1-free",
                    "Muse Ember 1.1 Free",
                    &["minimal", "low", "medium", "high"],
                    1_048_576,
                ),
                model(
                    "nemotron-3.5-lightning-free",
                    "Nemotron 3.5 Lightning Free",
                    &[],
                    262_144,
                ),
            ],
            default: Some("opencode/big-pickle".into()),
        },
    );
}

pub fn idle(s: &mut State) {
    open(s, ThreadStatus::Idle);
}

/// A second newline while the first is still moving, then a cleared draft.
pub fn multiline(s: &mut State) {
    use crate::motion::{Feed, Step};
    idle(s);
    const FIRST: &str = "Check the event log.";
    const SECOND: &str = "Trace the missing row.";
    s.composer.set_draft(FIRST);
    s.motion.play(Feed::new(vec![
        (
            0.4,
            Step::Act(|s| s.composer.set_draft(format!("{FIRST}\n{SECOND}"))),
        ),
        (
            0.53,
            Step::Act(|s| {
                s.composer
                    .set_draft(format!("{FIRST}\n{SECOND}\nInclude the query."))
            }),
        ),
        (1.1, Step::Act(|s| s.composer.set_draft(""))),
    ]));
}

pub fn suggestion(s: &mut State) {
    idle(s);
    s.composer.prefs.suggestions = true;
    s.composer.suggestion = super::suggestion::Suggestion::Ready {
        run: "r1".into(),
        text: "Show me how the store recovers from a failed write.".into(),
    };
}

pub fn pull_reference(s: &mut State) {
    pull_menu(s, &crate::pulls::scenes::rows());
}

pub fn past_pulls(s: &mut State) {
    use ftll_protocol::git::PrState;
    let mut rows = crate::pulls::scenes::rows();
    for row in &mut rows {
        row.state = if row.number == 94 {
            PrState::Closed
        } else {
            PrState::Merged
        };
    }
    pull_menu(s, &rows);
}

fn pull_menu(s: &mut State, rows: &[ftll_protocol::pulls::Row]) {
    idle(s);
    s.composer.set_draft("Check the release notes against #9");
    let mut refs = super::references::References::new(s.composer.draft.text.find('#').unwrap(), "9");
    refs.history = rows.iter().all(|r| !r.state.is_open());
    refs.loaded(rows);
    s.composer.popover = Popover::Pulls(refs);
}

pub fn goal(s: &mut State) {
    idle(s);
    use ftll_protocol::{Todo, TodoStatus};
    let todos = [
        "Reproduce the jump",
        "Keep the selected line",
        "Check narrow widths",
        "Add a regression test",
    ]
    .into_iter()
    .enumerate()
    .map(|(i, content)| Todo {
        content: content.into(),
        status: match i {
            0 | 1 => TodoStatus::Completed,
            2 => TodoStatus::InProgress,
            _ => TodoStatus::Pending,
        },
    })
    .collect();
    crate::thread::scenes::Script::default()
        .run("goal-run", RunStatus::Completed)
        .item(
            "goal-request",
            ItemStatus::Completed,
            TurnItemBody::UserMessage {
                text: "/goal Keep the cursor visible at every width".into(),
                attachments: vec![],
            },
        )
        .item(
            "goal-plan",
            ItemStatus::Completed,
            TurnItemBody::TodoList { todos },
        )
        .item(
            "goal-update",
            ItemStatus::Completed,
            crate::thread::scenes::reply(
                "Both panes now follow the same line. I’ll check the behavior at narrow widths.",
            ),
        )
        .apply(s, "Keep the cursor in view");
    s.composer.commands.insert(
        "p-ftll".into(),
        vec![ftll_protocol::SlashCommand {
            name: "goal".into(),
            description: Some("Keep working until the objective is met".into()),
            skill: None,
        }],
    );
}

/// The open # menu grows above the composer, then a pick fills in the number.
pub fn references_arrive(s: &mut State) {
    use crate::motion::{Feed, Step};
    use ftll_protocol::{Reply, RequestId, pulls};
    idle(s);
    let prefix = "Check the release notes against ";
    s.composer.set_draft(format!("{prefix}#9"));
    let request = RequestId::from("recent-pulls");
    let mut refs = super::references::References::new(prefix.len(), "9");
    refs.request = Some(request.clone());
    s.composer.asked.insert(
        request.clone(),
        super::Asked::Pulls("p-ftll".into(), pulls::Filter::Open),
    );
    s.composer.popover = Popover::Pulls(refs);
    s.motion.play(Feed::new(vec![
        (
            0.3,
            Step::update(Update::Replied {
                request,
                reply: Reply::Pulls(pulls::Reply::List {
                    rows: crate::pulls::scenes::rows(),
                    me: None,
                }),
            }),
        ),
        (1.1, Step::Act(|s| s.accept_popover(1))),
    ]));
}

/// A prediction lands in an empty field. Tab takes it without sending.
pub fn suggestion_arrives(s: &mut State) {
    use crate::motion::{Feed, Step};
    idle(s);
    s.composer.prefs.suggestions = true;
    s.composer.suggestion = super::suggestion::Suggestion::Waiting {
        run: "r1".into(),
        request: "suggest-r1".into(),
    };
    s.motion.play(Feed::new(vec![
        (
            0.3,
            Step::update(Update::Replied {
                request: "suggest-r1".into(),
                reply: ftll_protocol::Reply::Suggestion {
                    text: Some("Show me how the store recovers from a failed write.".into()),
                },
            }),
        ),
        (
            1.1,
            Step::Act(|s| {
                s.use_suggestion();
            }),
        ),
    ]));
}

pub fn mention(s: &mut State) {
    open(s, ThreadStatus::Idle);
    s.composer.draft = TextEdit::new("Compare the projections with @proj");
    let file = |path: &str| FileMatch {
        path: path.into(),
        directory: false,
        positions: Vec::new(),
    };
    s.composer.popover = Popover::Files {
        local: vec![],
        start: 29,
        query: "proj".into(),
        selected: 0,
        results: vec![
            file("apps/daemon/src/store/projections.rs"),
            file("apps/daemon/src/projects.rs"),
            file("crates/ftll-protocol/src/model.rs"),
        ],
        asked: None,
    };
}

/// The user selects a file before the matching model arrives above it.
pub fn mentions_arrive(s: &mut State) {
    use crate::motion::{Feed, Step};
    use ftll_protocol::{Reply, RequestId};
    use rune::{Key, KeyEvent, Mods};

    idle(s);
    let project = s.current_project().unwrap();
    let catalog = s.composer.models.remove(&project).unwrap();
    let models = RequestId::from("list-models");
    s.composer
        .asked
        .insert(models.clone(), super::Asked::Models(project));
    s.composer.set_draft("Check the transition in @flash");
    s.draft_changed();
    let request = RequestId::from("find-files");
    s.composer.popover.asked(request.clone());
    s.composer.asked.insert(request.clone(), super::Asked::Files);
    let files = ["src/flash.rs", "tests/flash_test.rs"]
        .map(|path| FileMatch {
            path: path.into(),
            directory: false,
            positions: vec![],
        })
        .into();
    fn key(s: &mut State, key: Key) {
        super::popovers::key(
            s,
            &KeyEvent {
                key,
                mods: Mods::default(),
            },
        );
    }
    s.motion.play(Feed::new(vec![
        (
            0.3,
            Step::update(Update::Replied {
                request,
                reply: Reply::Files { files },
            }),
        ),
        (0.6, Step::Act(|s| key(s, Key::Down))),
        (
            1.2,
            Step::update(Update::Replied {
                request: models,
                reply: Reply::Models {
                    models: catalog.models,
                    default: catalog.default,
                },
            }),
        ),
        (1.9, Step::Act(|s| key(s, Key::Enter))),
    ]));
}

// Usage limits (U6)
/// The thread's last run failed on a used-up allowance, which resets in three hours.
pub fn limits(s: &mut State) {
    open(s, ThreadStatus::Failed);
    for thread in &mut s.store.shell.threads {
        if thread.id.as_str() == "t-sqlite" {
            thread.status = ThreadStatus::Failed;
            thread.sidebar.finished = 1;
        }
    }
    s.note_limit(&"t-sqlite".into(), true);
    exhausted(s);
}

pub(crate) fn exhausted(s: &mut State) {
    use ftll_protocol::composer::{UsageLimits, UsageMeter};
    let now = s.sidebar.now();
    let meter = |label: &str, percent: f32, limited: bool| UsageMeter {
        label: label.into(),
        percent,
        limited,
        resets_at: Some(now + 3 * 3_600_000),
    };
    s.limits_arrived(
        "p-ftll".into(),
        Some(UsageLimits {
            account: "Team Zen".into(),
            meters: vec![
                meter("Rolling", 100.0, true),
                meter("Weekly", 64.0, false),
                meter("Monthly", 22.0, false),
            ],
            url: None,
        }),
    );
}

/// The same, set to resume when the limit resets.
pub fn limits_resuming(s: &mut State) {
    limits(s);
    // Resume at reset (U6): as the machine reports it.
    let resume = ftll_protocol::ResumeAt {
        after: 1,
        at: s.sidebar.now() + 3 * 3_600_000,
    };
    for thread in &mut s.store.shell.threads {
        if thread.id.as_str() == "t-sqlite" {
            thread.resume_at = Some(resume);
        }
    }
}

// Context chips (U6)
/// A terminal's excerpt brought along with a question.
pub fn context(s: &mut State) {
    open(s, ThreadStatus::Idle);
    s.composer.draft = TextEdit::new("Why does the release build fail to link?");
    s.add_context(
        super::context::Source::Terminal,
        "   Compiling ftll-desktop v0.0.1\nerror: linking with `cc` failed: exit status: 1\n  = note: ld: library 'iconv' not found\nerror: could not compile `ftll-desktop`".into(),
    );
}

// `$` skills (U6)
/// The project's skills, as the backend lists them beside its commands.
pub fn with_skills(s: &mut State) {
    open(s, ThreadStatus::Idle);
    let skill = |id: &str, name: &str, description: &str| ftll_protocol::SlashCommand {
        name: name.into(),
        description: Some(description.into()),
        skill: Some(id.into()),
    };
    s.composer.commands.insert(
        "p-ftll".into(),
        vec![
            ftll_protocol::SlashCommand {
                name: "review".into(),
                description: Some("Review the working tree".into()),
                skill: None,
            },
            skill("skl_pdf", "pdf", "Read, fill and merge PDF files"),
            skill(
                "skl_perf",
                "perf-profile",
                "Profile a release build and read the flame graph",
            ),
            skill("skl_deslop", "deslop-ui", "Find and fix generic UI design tells"),
        ],
    );
}

/// `$p` typed: the skills menu open.
pub fn skills(s: &mut State) {
    with_skills(s);
    s.composer.draft = TextEdit::new("Profile the transcript scroll with $p");
    s.composer.popover = Popover::Skills {
        start: 36,
        query: "p".into(),
        selected: 0,
    };
}

pub fn compare(s: &mut State) {
    idle(s);
    crate::hub::scenes::with_hubs(s, vec![crate::hub::scenes::hub()]);
    s.composer.set_draft("Find a smaller fix for the replay race.");
    s.composer.picker = Some(Picker::Model {
        search: Box::default(),
        selected: 0,
    });
    s.composer.compare = Some(vec![
        "opencode/big-pickle".into(),
        "opencode/deepseek-v4.1-flash-free".into(),
    ]);
}

/// Deselect and restore the second model without moving the send target.
pub fn compare_picks(s: &mut State) {
    use crate::motion::{Feed, Step};
    compare(s);
    let toggle = || Step::Act(|s| s.toggle_comparison_model("opencode/deepseek-v4.1-flash-free".into()));
    s.motion.play(Feed::new(vec![(0.3, toggle()), (1.0, toggle())]));
}

pub fn models(s: &mut State) {
    open(s, ThreadStatus::Idle);
    // BYOK (K1): two OpenCode accounts, so the picker names the one in use.
    use ftll_protocol::credential::{Account, Kind};
    let account = crate::settings::scenes::account;
    s.settings.accounts.list = Some(vec![
        Account {
            active: true,
            ..account("acc_zen", "opencode", "Team Zen", Kind::Oauth)
        },
        account("acc_free", "opencode", "Personal", Kind::Oauth),
    ]);
    s.composer.picker = Some(Picker::Model {
        search: Box::default(),
        selected: 1,
    });
}

pub fn queue(s: &mut State) {
    open(s, ThreadStatus::Running);
    let view = s.store.threads.get_mut(&"t-sqlite".into()).expect("open made it");
    view.queue = vec![
        QueuedMessage {
            login: None,
            waiting_for_slot: false,
            command: None,
            id: "q1".into(),
            text: "Then add a test for a failed batch.".into(),
            attachments: Vec::new(),
            error: None,
            returned: false,
            maybe_received: false,
            item: None,
        },
        QueuedMessage {
            login: None,
            waiting_for_slot: false,
            command: None,
            id: "q2".into(),
            text: "And document the migration.".into(),
            attachments: vec![AttachmentMeta {
                name: "notes.md".into(),
                kind: ftll_protocol::AttachmentKind::File,
                size: Some(812),
                mime: None,
            }],
            error: None,
            returned: false,
            maybe_received: false,
            item: None,
        },
    ];
    s.composer.draft = TextEdit::new("Also check the receipts table");
}

pub fn queue_slot(s: &mut State) {
    queue_paused(s);
    let view = s.store.threads.get_mut(&"t-sqlite".into()).unwrap();
    view.queue.truncate(1);
    view.queue[0].waiting_for_slot = true;
    view.thread.machine = Some("studio".into());
    view.thread.sidebar.waiting_for_slot = true;
    let row = s
        .store
        .shell
        .threads
        .iter_mut()
        .find(|t| t.id == view.thread.id)
        .unwrap();
    row.status = view.thread.status;
    row.sidebar.waiting_for_slot = true;
    row.machine.clone_from(&view.thread.machine);
}

/// A message that met the agent busy with work of its own, back at the head of the queue.
pub fn queue_returned(s: &mut State) {
    queue(s);
    let view = s
        .store
        .threads
        .get_mut(&"t-sqlite".into())
        .expect("queue made it");
    view.queue[0].returned = true;
    // It came back from the first message's place in the transcript, which waits hidden.
    view.queue[0].item = view.items.first().map(|item| item.id.clone());
    s.composer.set_draft("");
    // Changed in place, so the transcript is told, as an update would.
    s.transcript.sync(s.store.threads.get(&"t-sqlite".into()));
}

/// The queue after Stop: idle, the last run interrupted, the first message unable to go.
pub fn queue_paused(s: &mut State) {
    queue(s);
    let view = s
        .store
        .threads
        .get_mut(&"t-sqlite".into())
        .expect("queue made it");
    view.thread.status = ThreadStatus::Idle;
    view.runs[0].status = RunStatus::Interrupted;
    view.queue[1].error = Some("notes.md doesn't exist in the project".into());
    if let Some(item) = view.items.last_mut() {
        item.body = TurnItemBody::AssistantMessage {
            text: "`Store::append` writes each batch in one SQLite transaction.".into(),
            streaming: false,
        };
    }
    s.composer.set_draft("");
}

/// A message that may not have reached the agent: why, with Retry and Discard.
pub fn undelivered(s: &mut State) {
    open(s, ThreadStatus::Idle);
    let view = s.store.threads.get_mut(&"t-sqlite".into()).expect("open made it");
    // The transport dropped before a reply arrived.
    view.items.truncate(1);
    view.undelivered = vec![ftll_protocol::Undelivered {
        item: "u1".into(),
        error: "opencode session.prompt: connection reset".into(),
        state: ftll_protocol::DeliveryState::Unconfirmed,
    }];
    s.transcript.timeline.invalidate();
    s.transcript.sync(s.store.threads.get(&"t-sqlite".into()));
}

pub fn attachments(s: &mut State) {
    open(s, ThreadStatus::Idle);
    s.composer.draft = TextEdit::new("What's wrong in this screenshot?");
    s.images
        .get_or_insert_with(|| Arc::new(rune::ImageCache::new(Arc::new(|| {}))));
    let png = rune::ClipboardImage::from_png(crate::thread::scenes::header_png(true)).unwrap();
    s.paste(&rune::ClipboardContent::new("").with_image(png));
    // Snapshots draw one frame. Only the scene waits for the preview.
    s.composer.attachments[0]
        .preview
        .as_ref()
        .unwrap()
        .wait()
        .unwrap();
    let log = s.composer.next_id();
    let folder = s.composer.next_id();
    s.composer.attachments.extend([
        Pending::bytes(log, "error.log".into(), "text/plain".into(), vec![b'x'; 2_400]),
        Pending::path(folder, "/Users/you/src/ftll/docs".into()),
    ]);
}

/// A model, a project and a thread alongside a matching workspace file.
pub fn mixed_mentions(s: &mut State) {
    idle(s);
    s.store.shell.projects[1].name = "OpenCode docs".into();
    s.store.shell.projects[1].path = "/Users/you/src/opencode-docs".into();
    s.store.shell.threads[0].title = "Check OpenCode reconnects".into();
    s.composer.set_draft("Compare the changes in @open");
    s.draft_changed();
    if let Popover::Files { results, .. } = &mut s.composer.popover {
        results.push(FileMatch {
            path: "crates/ftll-opencode/src/openapi.rs".into(),
            directory: false,
            positions: vec![],
        });
    }
}

/// Losing the last search result leaves the cursor in the same field.
/// The selected model changes when the thread confirms it.
pub fn pickers(s: &mut State) {
    use crate::motion::{Feed, Step};
    models(s);
    s.composer.picker = None;
    fn filter(s: &mut State, query: &str) {
        let Some(Picker::Model { search, selected }) = &mut s.composer.picker else {
            return;
        };
        **search = rune::TextEdit::new(query);
        *selected = 0;
    }
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(State::open_model_picker)),
        (1.1, Step::Act(|s| filter(s, "muse"))),
        (1.8, Step::Act(|s| filter(s, "muse x"))),
        (2.5, Step::Act(|s| filter(s, ""))),
        (
            3.2,
            Step::Act(|s| s.choose_model("opencode/muse-ember-1.1-free".into())),
        ),
        (
            3.35,
            Step::update(crate::motion::event(
                Topic::Thread("t-sqlite".into()),
                10,
                ftll_protocol::Event::ThreadConfigured {
                    thread: "t-sqlite".into(),
                    model: Some("opencode/muse-ember-1.1-free".into()),
                    variant: Some("high".into()),
                },
            )),
        ),
        (3.9, Step::Act(State::open_effort_picker)),
        (4.6, Step::Act(|s| s.composer.picker = None)),
        (5.3, Step::Act(State::toggle_mode_picker)),
        (6.0, Step::Act(State::toggle_mode_picker)),
    ]));
}

/// The plan advances. Pause and Clear take effect on the agent's reply.
pub fn goal_changes(s: &mut State) {
    use crate::motion::{Feed, Step, event};
    use ftll_protocol::{Event, TodoStatus};
    goal(s);
    let view = s.thread().unwrap();
    let request = view.items[0].clone();
    let mut plan = view.items[1].clone();
    let TurnItemBody::TodoList { todos } = &mut plan.body else {
        unreachable!()
    };
    todos[2].status = TodoStatus::Completed;
    let update = |seq, item: TurnItem| {
        Step::update(event(
            Topic::Thread(item.thread.clone()),
            seq,
            Event::ItemUpserted { item },
        ))
    };
    let next = |ordinal, body| TurnItem {
        id: ftll_protocol::TurnItemId(format!("goal-{ordinal}")),
        ordinal,
        body,
        ..request.clone()
    };
    let command = |ordinal, command: &str| {
        next(
            ordinal,
            TurnItemBody::UserMessage {
                text: format!("/goal {command}"),
                attachments: vec![],
            },
        )
    };
    let reply = |ordinal, message: &str| {
        next(
            ordinal,
            TurnItemBody::SystemNotice {
                message: message.into(),
            },
        )
    };
    s.motion.play(Feed::new(vec![
        (0.4, update(101, plan)),
        (1.1, update(102, command(3, "pause"))),
        (
            1.8,
            update(
                103,
                reply(4, "Paused goal\nKeep the cursor visible at every width"),
            ),
        ),
        (2.5, update(104, command(5, "clear"))),
        (3.2, update(105, reply(6, "No goal is set."))),
        (
            3.9,
            update(106, command(7, "Keep the cursor visible at every width")),
        ),
    ]));
}

/// A failed turn first reports a limit without a reset time. The meter
/// arrives while the explanation is open. The machine confirms both edits.
pub fn capacity(s: &mut State) {
    use crate::motion::{Feed, Step, event};
    use ftll_protocol::{Event, Reply, RequestId, ResumeAt};
    scenes::states::limited(s);
    let thread = s.store.shell.thread(s.selected.as_ref().unwrap()).unwrap();
    let resume = ResumeAt {
        after: thread.sidebar.finished,
        at: s.reset_at().unwrap(),
    };
    let project = thread.project.clone();
    let limits = s.composer.limits.remove(&project).unwrap().limits;
    let request = RequestId::from("project-limits");
    s.composer
        .asked
        .insert(request.clone(), super::Asked::Limits(project));
    let details = || Step::Act(|s| s.toggle("error-details-e1"));
    let schedule = |seq, resume| {
        Step::update(event(
            Topic::Shell,
            seq,
            Event::ThreadResumeSet {
                thread: "t-stream".into(),
                resume,
            },
        ))
    };
    s.motion.play(Feed::new(vec![
        (0.4, details()),
        (
            1.1,
            Step::update(Update::Replied {
                request,
                reply: Reply::UsageLimits { limits },
            }),
        ),
        (1.8, details()),
        (2.5, schedule(102, Some(resume))),
        (3.2, schedule(103, None)),
    ]));
}

/// A message arrives while Clear is open. Only the two messages the user
/// saw when they pressed Clear leave, in the order the machine removes them.
pub fn queue_changes(s: &mut State) {
    use crate::motion::{Feed, Step, event};
    use ftll_protocol::Event;
    queue_paused(s);
    s.outbox = Some(Arc::new(scenes::motion::Asked::default()));
    let thread = || ftll_protocol::ThreadId::from("t-sqlite");
    let change = |seq, e| Step::update(event(Topic::Thread(thread()), seq, e));
    let ack = || {
        Step::Answer(|s| {
            let (request, _) = s
                .composer
                .asked
                .iter()
                .find(|(_, a)| matches!(a, super::Asked::ClearQueue(_, _)))?;
            Some(Update::Replied {
                request: request.clone(),
                reply: ftll_protocol::Reply::Accepted,
            })
        })
    };
    let next = QueuedMessage {
        login: None,
        waiting_for_slot: false,
        command: None,
        id: "q3".into(),
        text: "Check the migration on an empty database.".into(),
        ..s.thread().unwrap().queue[0].clone()
    };
    let mut returned = next.clone();
    returned.returned = true;
    returned.item = Some("u1".into());
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(State::ask_clear_queue)),
        (1.1, Step::Act(|s| s.composer.clear_queue.clear())),
        (
            1.8,
            change(
                10,
                Event::QueueMoved {
                    thread: thread(),
                    id: "q2".into(),
                    to: 0,
                },
            ),
        ),
        (2.5, Step::Act(State::ask_clear_queue)),
        (
            3.2,
            change(
                11,
                Event::QueueAdded {
                    thread: thread(),
                    message: next,
                },
            ),
        ),
        (3.9, Step::Act(State::confirm_clear_queue)),
        (
            4.0,
            change(
                12,
                Event::QueueRemoved {
                    thread: thread(),
                    id: "q1".into(),
                },
            ),
        ),
        (4.02, ack()),
        (
            4.1,
            change(
                13,
                Event::QueueRemoved {
                    thread: thread(),
                    id: "q2".into(),
                },
            ),
        ),
        (4.12, ack()),
        (
            4.8,
            change(
                14,
                Event::QueueRemoved {
                    thread: thread(),
                    id: "q3".into(),
                },
            ),
        ),
        (
            5.5,
            change(
                15,
                Event::QueueReturned {
                    thread: thread(),
                    message: returned,
                },
            ),
        ),
    ]));
}

/// Scheduling a retry on an exhausted account changes the action in place.
pub fn retry_limit(s: &mut State) {
    use crate::motion::{Feed, Step, event};
    use ftll_protocol::{Event, ResumeAt};
    limits(s);
    let schedule = |seq, resume| {
        Step::update(event(
            Topic::Shell,
            seq,
            Event::ThreadResumeSet {
                thread: "t-sqlite".into(),
                resume,
            },
        ))
    };
    let resume = ResumeAt {
        after: 1,
        at: s.reset_at().unwrap(),
    };
    s.motion.play(Feed::new(vec![
        (0.4, schedule(10, Some(resume))),
        (1.1, schedule(11, None)),
    ]));
}

pub fn delivery_retry(s: &mut State) {
    use crate::motion::{Feed, Step, event};
    use ftll_protocol::Event;
    undelivered(s);
    let thread = || ftll_protocol::ThreadId::from("t-sqlite");
    let change = |seq, e| Step::update(event(Topic::Thread(thread()), seq, e));
    let retry = |seq| {
        change(
            seq,
            Event::DeliveryRetrying {
                thread: thread(),
                item: "u1".into(),
            },
        )
    };
    s.motion.play(Feed::new(vec![
        (0.4, retry(10)),
        (
            1.1,
            change(
                11,
                Event::DeliveryFailed {
                    thread: thread(),
                    item: "u1".into(),
                    error: "The agent is busy.".into(),
                    refused: true,
                },
            ),
        ),
        (1.8, retry(12)),
        (
            2.5,
            change(
                13,
                Event::DeliveryCleared {
                    thread: thread(),
                    item: "u1".into(),
                },
            ),
        ),
    ]));
}

fn login_thread(s: &mut State, status: ThreadStatus) {
    use ftll_protocol::credential::{AccountId, LoginChoice, Pin};
    open(s, status);
    let choices: Vec<_> = [("acc_work", "Work"), ("acc_personal", "Personal")]
        .into_iter()
        .map(|(id, label)| LoginChoice {
            pin: Pin {
                account: AccountId(id.into()),
                version: 7,
            },
            label: label.into(),
            active: id == "acc_work",
        })
        .collect();
    let view = s
        .store
        .threads
        .get_mut(&ftll_protocol::ThreadId::from("t-sqlite"))
        .unwrap();
    let mut chat = model("gpt-4.1", "GPT-4.1", &[], 1_048_576);
    chat.provider = "openai".into();
    chat.provider_name = "OpenAI".into();
    chat.id = "openai/gpt-4.1".into();
    view.thread.model = Some(chat.id.clone());
    view.thread.variant = None;
    s.composer
        .models
        .get_mut(&view.thread.project)
        .unwrap()
        .models
        .insert(0, chat);
    if status == ThreadStatus::Running {
        view.runs[0].login = Some(choices[1].pin.clone());
    } else {
        view.thread.login.pin = Some(choices[1].pin.clone());
        view.thread.login.revision = 3;
    }
    s.composer.logins.choices = choices;
}

pub fn logins(s: &mut State) {
    login_thread(s, ThreadStatus::Idle);
    s.open_logins();
}

pub fn login_running(s: &mut State) {
    login_thread(s, ThreadStatus::Running);
}

pub fn login_missing(s: &mut State) {
    login_thread(s, ThreadStatus::Idle);
    s.composer.logins.choices.pop();
    s.open_logins();
}

pub(crate) fn code_account(s: &mut State) {
    use ftll_protocol::credential::{AccountId, LoginChoice, Pin};
    let mut chat = model("gpt-5.4", "GPT-5.4", &[], 400_000);
    chat.id = "openai/gpt-5.4".into();
    chat.provider = "openai".into();
    chat.provider_name = "OpenAI".into();
    let Some(thread) = s.selected.as_ref().and_then(|id| s.store.threads.get_mut(id)) else {
        return;
    };
    s.composer.models.insert(
        thread.thread.project.clone(),
        Models {
            models: vec![chat],
            default: None,
        },
    );
    let pin = Pin {
        account: AccountId("acc_work".into()),
        version: 7,
    };
    thread.thread.login.pin = Some(pin.clone());
    s.composer.logins.choices = vec![LoginChoice {
        pin,
        label: "Work".into(),
        active: true,
    }];
}
