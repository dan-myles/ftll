//! Board scenes, on the live swarm's page: the Tasks view of a Board ten thousand tasks long, the
//! Posts view with a question waiting on you, a task's detail waiting on a review grant, and a
//! Board with nothing on it yet.

use ftll_client::{Topic, Update};
use ftll_protocol::hub::board::{
    BoardPage, BoardView, LabelCount, Lease, LinkedArtifact, Post, PostKind, Review, Summary, Tab, Task,
    TaskDetail, TaskRef, TaskStatus, Waiting,
};
use ftll_protocol::{ProjectId, StreamItem};

use crate::app::State;
use crate::scenes::SCENE_EPOCH;

const PROJECT: &str = "p-ftll";
const MIN: i64 = 60_000;

fn task(seq: u64, title: &str, status: TaskStatus, priority: u8, labels: &[&str], ago: i64) -> Task {
    Task {
        seq,
        title: title.into(),
        status,
        priority,
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        depends_on: Vec::new(),
        blocked: false,
        lease: None,
        review: None,
        created_at: SCENE_EPOCH - ago * MIN - 3_600_000,
        updated_at: SCENE_EPOCH - ago * MIN,
        artifacts: Vec::new(),
    }
}

fn lease(title: &str, machine: &str, left: i64) -> Lease {
    Lease {
        thread: format!("t-{}", title.to_lowercase().replace(' ', "-"))
            .as_str()
            .into(),
        machine: machine.into(),
        title: title.into(),
        until: SCENE_EPOCH + left * MIN,
    }
}

fn tasks() -> Vec<Task> {
    let mut list = Vec::new();
    let mut t = task(
        10_388,
        "Retry a lease renewal the link dropped",
        TaskStatus::InProgress,
        0,
        &["leases"],
        2,
    );
    t.lease = Some(lease("Lease renewal retries", "cedar", 27));
    list.push(t);
    let mut t = task(
        10_402,
        "Load Board tasks a page at a time",
        TaskStatus::InReview,
        1,
        &["board", "perf"],
        6,
    );
    t.review = Some(Review {
        branch: Some("feat/board-pages".into()),
        head: Some("9f3c2a1".into()),
        pr: Some("https://github.com/dan-myles/ftll/pull/61".into()),
        round: 2,
        cap: 2,
        waiting: true,
        ask: 3,
    });
    t.status = TaskStatus::InProgress;
    t.lease = Some(lease("Board pages", "Iris", 18));
    list.push(t);
    let mut t = task(
        10_377,
        "Label facets count under the other filters",
        TaskStatus::InReview,
        1,
        &["board", "ui"],
        14,
    );
    t.review = Some(Review {
        branch: Some("feat/facets".into()),
        head: Some("2b81d0e".into()),
        pr: None,
        round: 1,
        cap: 2,
        waiting: false,
        ask: 0,
    });
    list.push(t);
    list.push(task(
        10_405,
        "Wake the swarm when a lease runs out",
        TaskStatus::Todo,
        1,
        &["leases"],
        21,
    ));
    let mut t = task(
        10_406,
        "Unblock dependents in the same transaction",
        TaskStatus::Todo,
        2,
        &["board"],
        25,
    );
    t.blocked = true;
    t.depends_on = vec![10_402];
    list.push(t);
    list.push(task(
        10_391,
        "Snapshot the Board tab in both themes",
        TaskStatus::Todo,
        2,
        &["ui"],
        40,
    ));
    list.push(task(
        10_360,
        "Bound every list the tool returns",
        TaskStatus::Done,
        2,
        &["board"],
        75,
    ));
    list.push(task(
        10_342,
        "Review-round cap with a grant only a person gives",
        TaskStatus::Done,
        1,
        &["review"],
        130,
    ));
    list.push(task(
        10_330,
        "Mentions notify the threads they name",
        TaskStatus::Done,
        3,
        &["posts"],
        190,
    ));
    list
}

fn page(view: BoardView) -> BoardPage {
    BoardPage {
        view,
        total: 10_412,
        tasks: tasks(),
        posts: Vec::new(),
        labels: vec![
            LabelCount {
                label: "board".into(),
                count: 4_120,
            },
            LabelCount {
                label: "ui".into(),
                count: 2_031,
            },
            LabelCount {
                label: "leases".into(),
                count: 1_206,
            },
            LabelCount {
                label: "perf".into(),
                count: 618,
            },
            LabelCount {
                label: "review".into(),
                count: 342,
            },
            LabelCount {
                label: "posts".into(),
                count: 97,
            },
        ],
        counts: vec![
            (TaskStatus::Todo, 2_874),
            (TaskStatus::InProgress, 6),
            (TaskStatus::InReview, 3),
            (TaskStatus::Done, 7_411),
            (TaskStatus::Cancelled, 118),
        ],
        channels: vec!["general".into(), "review".into()],
        detail: None,
        waiting: 2,
    }
}

/// The swarm's Board summary as its hub carries it: the grant on #10402 and one question.
fn summarize(s: &mut State) {
    if let Some(hub) = s.store.hubs.hubs.first_mut() {
        hub.board = Summary {
            waiting: 2,
            items: vec![
                Waiting::Grant {
                    seq: 10_402,
                    title: "Load Board tasks a page at a time".into(),
                },
                Waiting::Post {
                    post: 44,
                    kind: PostKind::Question,
                    author: "Board pages".into(),
                    body: "Should a cancelled task still count toward its label's facet?".into(),
                },
            ],
        };
    }
    s.hub_sync();
}

fn show(s: &mut State, page: BoardPage) {
    if page.waiting > 0 {
        summarize(s);
    }
    // The overview and Board count the same tasks.
    if !page.counts.is_empty()
        && let Some(hub) = s.store.hubs.hubs.first_mut()
    {
        let count = |want: &[TaskStatus]| -> u64 {
            page.counts
                .iter()
                .filter(|(k, _)| want.contains(k))
                .map(|(_, n)| u64::from(*n))
                .sum()
        };
        hub.metrics.tasks_open =
            count(&[TaskStatus::Todo, TaskStatus::InProgress, TaskStatus::InReview]) as _;
        hub.metrics.tasks_done = count(&[TaskStatus::Done]) as _;
    }
    s.apply(Update::Stream {
        topic: Topic::Board,
        item: StreamItem::Board(Box::new(page)),
    });
}

fn view(s: &State) -> BoardView {
    let b = &s.hub.board;
    BoardView {
        project: ProjectId(PROJECT.into()),
        tab: b.tab,
        labels: b.labels.clone(),
        status: b.status,
        sort: b.sort,
        channel: b.channel.clone(),
        offset: b.offset,
        limit: super::PAGE,
        open: b.open,
    }
}

/// The swarm page with its Board open on the Tasks view.
pub fn board(s: &mut State) {
    crate::hub::scenes::page(s);
    s.show_board(true);
    show(s, page(view(s)));
}

/// A task starts and then enters review, with a new holder on its second line.
pub fn progress(s: &mut State) {
    use crate::motion::{Feed, Step};
    board(s);
    let mut next = page(view(s));
    let mut beats = Vec::new();
    for (at, status) in [(0.35, TaskStatus::InProgress), (1.05, TaskStatus::InReview)] {
        let task = next.tasks.iter_mut().find(|task| task.seq == 10_405).unwrap();
        for (kind, count) in &mut next.counts {
            if *kind == task.status {
                *count -= 1;
            } else if *kind == status {
                *count += 1;
            }
        }
        task.status = status;
        task.lease = (status == TaskStatus::InProgress).then(|| lease("Lease wakeups", "cedar", 27));
        task.updated_at = SCENE_EPOCH;
        beats.push((
            at,
            Step::update(Update::Stream {
                topic: Topic::Board,
                item: StreamItem::Board(Box::new(next.clone())),
            }),
        ));
    }
    s.motion.play(Feed::new(beats));
}

/// The same Board on its Posts view, a question waiting on you.
pub fn posts(s: &mut State) {
    crate::hub::scenes::page(s);
    s.show_board(true);
    s.board_tab(Tab::Posts);
    let post =
        |id: u64, kind: PostKind, author: &str, body: &str, channel: &str, waiting: bool, ago: i64| Post {
            id,
            channel: channel.into(),
            kind,
            thread: Some(format!("t-{id}").as_str().into()),
            author: author.into(),
            body: body.into(),
            task: id.is_multiple_of(2).then_some(10_402),
            mentions: Vec::new(),
            waiting,
            at: SCENE_EPOCH - ago * MIN,
        };
    let mut p = page(view(s));
    p.tasks.clear();
    p.total = 5;
    p.posts = vec![
        post(
            44,
            PostKind::Question,
            "Board pages",
            "Should a cancelled task still count toward its label's facet?",
            "general",
            true,
            3,
        ),
        post(
            43,
            PostKind::Decision,
            "ftll swarm",
            "The Construct sets lease times on its own clock.",
            "general",
            false,
            18,
        ),
        post(
            42,
            PostKind::Handoff,
            "Lease renewal retries",
            "Renewal retries are in; #10405 can start from here.",
            "general",
            false,
            35,
        ),
        post(
            41,
            PostKind::Review,
            "Label facets",
            "Round 1 is up: feat/facets at 2b81d0e.",
            "review",
            false,
            52,
        ),
        post(
            40,
            PostKind::Status,
            "Board pages",
            "Paging works at 10k tasks; checking the sort next.",
            "general",
            false,
            70,
        ),
    ];
    show(s, p);
}

/// A task's detail: its third review round waits on your grant.
pub fn task_detail(s: &mut State) {
    crate::hub::scenes::page(s);
    s.show_board(true);
    s.board_open(Some(10_402));
    let mut p = page(view(s));
    let task = p
        .tasks
        .iter()
        .find(|t| t.seq == 10_402)
        .cloned()
        .expect("the scene's task");
    p.detail = Some(TaskDetail {
        task,
        body: "Answer `subscribe_board` a page at a time: the tasks the view asks for, its total, the label facets \
               and the counts by status. Nothing in the app may hold the whole Board."
            .into(),
        result: Some("Pages answer in under a millisecond at 10k tasks; the facet query uses the label index.".into()),
        creator: "ftll swarm".into(),
        depends_on: vec![TaskRef {
            seq: 10_360,
            title: "Bound every list the tool returns".into(),
            status: TaskStatus::Done,
        }],
        dependents: vec![TaskRef {
            seq: 10_406,
            title: "Unblock dependents in the same transaction".into(),
            status: TaskStatus::Todo,
        }],
        // S5: one artifact published, one not yet.
        artifacts: vec![
            LinkedArtifact {
                slug: "board-paging".into(),
                title: Some("How the Board pages".into()),
            },
            LinkedArtifact {
                slug: "facet-bench".into(),
                title: None,
            },
        ],
    });
    show(s, p);
}

pub fn stale_review(s: &mut State) {
    task_detail(s);
    let task = &mut s.store.board.as_mut().unwrap().detail.as_mut().unwrap().task;
    s.hub
        .board
        .drafts
        .begin_review(task, "Check both desktop widths before landing.".into());
    task.review.as_mut().unwrap().ask += 1;
}

/// Reply to the question while its author and full text are visible.
pub fn reply(s: &mut State) {
    posts(s);
    s.board_reply(44);
}

pub fn new_task(s: &mut State) {
    empty(s);
    s.board_new_task();
}

pub fn new_post(s: &mut State) {
    posts(s);
    s.board_new_post();
}

/// Open a task, receive a lease renewal and a grant, then return to the updated list.
pub fn review(s: &mut State) {
    use crate::motion::{Feed, Step};
    let update = |page| {
        Step::update(Update::Stream {
            topic: Topic::Board,
            item: StreamItem::Board(Box::new(page)),
        })
    };
    task_detail(s);
    let mut detail = s.board_page().unwrap().clone();
    s.board_open(None);
    show(s, page(view(s)));
    let mut steps = vec![
        (0.3, Step::Act(|s| s.board_open(Some(10_402)))),
        (0.45, update(detail.clone())),
    ];
    let task = &mut detail.detail.as_mut().unwrap().task;
    task.lease.as_mut().unwrap().until += 10 * MIN;
    steps.push((1.0, update(detail.clone())));
    let task = &mut detail.detail.as_mut().unwrap().task;
    let review = task.review.as_mut().unwrap();
    review.waiting = false;
    review.cap += 1;
    *detail.tasks.iter_mut().find(|row| row.seq == task.seq).unwrap() = task.clone();
    detail.waiting -= 1;
    steps.push((1.6, update(detail.clone())));
    steps.push((2.4, Step::Act(|s| s.board_open(None))));
    detail.view.open = None;
    detail.detail = None;
    steps.push((2.55, update(detail)));
    s.motion.play(Feed::new(steps));
}

/// A Board with nothing on it yet.
pub fn empty(s: &mut State) {
    crate::hub::scenes::page(s);
    if let Some(hub) = s.store.hubs.hubs.first_mut() {
        hub.metrics.tasks_open = 0;
        hub.metrics.tasks_done = 0;
    }
    s.show_board(true);
    show(
        s,
        BoardPage {
            view: view(s),
            total: 0,
            tasks: Vec::new(),
            posts: Vec::new(),
            labels: Vec::new(),
            counts: Vec::new(),
            channels: Vec::new(),
            detail: None,
            waiting: 0,
        },
    );
}
