//! Thread extras scenes: the Details tab, a fork's link back, and an image open full size.

use ftll_client::{Topic, Update};
use ftll_protocol::{
    ForkOrigin, GitStatus, ItemStatus, RunStatus, StreamItem, Todo, TodoStatus, TokenUsage, TurnItemBody,
};

use crate::app::State;
use crate::thread::scenes::{Script, reply, user};

const THREAD: &str = "t-stream";

fn usage(input: u64, output: u64, cost: f64) -> TurnItemBody {
    TurnItemBody::Usage {
        usage: TokenUsage {
            input,
            output,
            reasoning: 0,
            cache_read: input * 6,
            cache_write: 0,
            cost,
        },
    }
}

/// The open thread, changed as `change` says, in the shell and the open view alike.
fn with_thread(s: &mut State, change: impl Fn(&mut ftll_protocol::Thread)) {
    if let Some(view) = s.store.threads.get_mut(&THREAD.into()) {
        change(&mut view.thread);
    }
    for t in &mut s.store.shell.threads {
        if t.id.as_str() == THREAD {
            change(t);
        }
    }
    s.transcript.epoch += 1;
}

fn origin() -> ForkOrigin {
    ForkOrigin {
        side_chat: false,
        thread: "t-unread".into(),
        item: Some("a1".into()),
        title: "Explain the event log".into(),
    }
}

/// A forked thread on studio with a pull request, tasks, a subagent and usage, its Details tab
/// open.
pub fn details(s: &mut State) {
    crate::scenes::sidebar_statuses(s);
    crate::machines::scenes::with_fleet(s, crate::machines::scenes::fleet());
    let todos = vec![
        Todo {
            content: "Index branches and pull requests".into(),
            status: TodoStatus::Completed,
        },
        Todo {
            content: "Mark matched words in results".into(),
            status: TodoStatus::InProgress,
        },
        Todo {
            content: "Open a hit at its message".into(),
            status: TodoStatus::Pending,
        },
    ];
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item(
            "u1",
            ItemStatus::Completed,
            user("Make search cover branches and pull requests."),
        )
        .item("p1", ItemStatus::Completed, TurnItemBody::TodoList { todos })
        .item(
            "s1",
            ItemStatus::Completed,
            TurnItemBody::Subagent {
                session: "ses_child".into(),
                agent: "explore".into(),
                description: "Find the FTS5 tables".into(),
                prompt: "Find where the search index is created.".into(),
                result: Some("crates/ftll-store/src/migrations.rs".into()),
            },
        )
        .item(
            "a1",
            ItemStatus::Completed,
            reply("Titles now carry the branch and pull request."),
        )
        .item("x1", ItemStatus::Completed, usage(5_712, 1_099, 0.25));
    script.apply(s, "Search branches and pull requests");
    with_thread(s, |t| {
        t.machine = Some("studio".into());
        t.forked_from = Some(Box::new(origin()));
        t.pr = Some(crate::git::actions_scenes::pr(
            ftll_protocol::git::PrChecks::Passing,
            false,
        ));
    });
    s.apply(Update::Stream {
        topic: Topic::Thread(THREAD.into()),
        item: StreamItem::Git(GitStatus {
            workspace: "/Users/you/.ftll/worktrees/ftll/search-branches".into(),
            worktree: true,
            repo: true,
            branch: Some("ftll/search-branches".into()),
            head: Some("1f2e3d4".into()),
            upstream: Some("origin/ftll/search-branches".into()),
            ahead: 2,
            behind: 0,
            staged: 0,
            unstaged: 1,
            untracked: 0,
            conflicted: 0,
            base: Some("origin/main".into()),
            at: 0,
            remote: Some("origin".into()),
            ahead_of_base: Some(2),
            checkouts: Vec::new(),
        }),
    });
    // The composer's context usage, against the model's window.
    if let Some(view) = s.store.threads.get_mut(&THREAD.into()) {
        view.usage = Some(ftll_protocol::composer::Usage {
            context_tokens: 46_544,
            context_window: Some(200_000),
        });
    }
    s.git.open = true;
    s.git.tab = crate::git::Tab::Details;
    s.panel.width = Some(670.);
}

/// The thread's setup action drafts a request the user can edit.
pub fn setup(s: &mut State) {
    fork_link(s);
    crate::machines::scenes::with_fleet(s, crate::machines::scenes::fleet());
    s.git.open = true;
    s.git.tab = crate::git::Tab::Details;
    s.sidebar.closed = true;
}

/// A fork: its first line links back to the thread and response it came from.
pub fn fork_link(s: &mut State) {
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item("u1", ItemStatus::Completed, user("How does the event log fold?"))
        .item(
            "a1",
            ItemStatus::Completed,
            reply("Every client folds the same events, in order."),
        );
    script.apply(s, "Explain the event log (fork)");
    with_thread(s, |t| t.forked_from = Some(Box::new(origin())));
}

/// The image scene's picture open full size, decoded.
pub fn image_zoom(s: &mut State) {
    crate::thread::scenes::sent_images(s);
    crate::thread::images::open_at(s, &"u1".into(), 1);
    s.transcript.images.wait();
    s.transcript.images.poll();
}

pub fn image_pixels(s: &mut State) {
    image_zoom(s);
    crate::thread::images::magnify(s, 1.);
}

/// Follow a change of model, context use and the attached pull request.
pub fn inspect(s: &mut State) {
    use crate::motion::{Feed, Step};
    details(s);
    s.git.open = false;
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(|s| s.git.open = true)),
        (
            1.1,
            Step::Act(|s| with_thread(s, |t| t.model = Some("opencode/deepseek-v4.1-flash-free".into()))),
        ),
        (
            1.8,
            Step::Act(|s| {
                let view = s.store.threads.get_mut(&THREAD.into()).unwrap();
                view.usage.as_mut().unwrap().context_tokens = 58_368;
            }),
        ),
        (2.5, Step::Act(|s| with_thread(s, |t| t.pr = None))),
        (
            3.2,
            Step::Act(|s| {
                with_thread(s, |t| {
                    t.pr = Some(crate::git::actions_scenes::pr(
                        ftll_protocol::git::PrChecks::Passing,
                        false,
                    ))
                })
            }),
        ),
        (3.9, Step::Act(|s| s.git.open = false)),
    ]));
}
