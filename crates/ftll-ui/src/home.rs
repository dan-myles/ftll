//! Home: what the content area shows with no thread open (and behind ⌘K). One headline of where
//! things stand, one primary New thread, then what waits on you, what runs across machines and the
//! latest threads, on the sidebar's row rhythm. With no project yet, how to start.

use ftll_protocol::{Thread, ThreadStatus};
use rune::{El, FileDialogOptions, ScrollSpec, Tx, col, row};

use crate::app::State;
use crate::sidebar::Glance;
use crate::sidebar::threads::ago;
use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Status, Theme, glass, icon, motion, parts, size, space, text};

/// Threads listed in each section before the rest are left to the sidebar.
const LISTED: usize = 5;

/// The home, under a bar to hold the window by.
pub fn view(s: &State, th: &Theme) -> El {
    // Rebuilt when what it lists can change, never per frame: the shell, the swarms, the minute.
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (
        crate::sidebar::list::index(s).version,
        // A thread's status or title changes without moving the list's rows.
        s.store.shell.seq,
        crate::theme::key(th),
        s.sidebar.now() / 60_000,
        s.appearance.look.frame == ftll_design::window::Frame::L,
    )
        .hash(&mut h);
    for o in &s.orchestrators {
        (&o.id, &o.name, o.waiting, o.paused, o.running).hash(&mut h);
    }
    rune::memo("home", h.finish(), || build(s, th))
}

fn build(s: &State, th: &Theme) -> El {
    let shell = &s.store.shell;
    let body = if shell.projects.is_empty() {
        start(th)
    } else {
        overview(s, th)
    };
    // In the L frame its top bar holds the window; other frames need a bar of the home's own.
    let own_bar = s.appearance.look.frame != ftll_design::window::Frame::L;
    col()
        .key("empty-place")
        .grow(1.0)
        .w_full()
        .children(own_bar.then(|| glass::bar(th, row().key("empty-bar").window_drag().w_full().h(size::BAR))))
        .child(
            col()
                .key("home-scroll")
                .w_full()
                .grow(1.0)
                .h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .px(space::X8)
                .pt(space::X12)
                .pb(space::X8)
                .items_center()
                .child(body),
        )
}

/// No project yet: what a thread is, and the one way to begin.
fn start(th: &Theme) -> El {
    col()
        .key("empty")
        .w_full()
        .max_w(size::MEASURE)
        .gap(space::X3)
        .child(text::line(th, "Start with a project", text::TITLE).color(th.ink))
        .child(
            text::para(
                th,
                "Add a project folder, then start a thread in it. Each thread is one agent working in that folder, on this machine or another.",
                text::READ,
            )
            .key("detail")
            .color(th.ink2),
        )
        .child(
            row().pt(space::X2).child(
                theme::button(th, "empty-browse", "Choose folder…", Tone::Primary).on_press_tx(
                    |_: &mut State, tx: &mut Tx| {
                        let options = FileDialogOptions {
                            title: "Add a project folder".into(),
                            ..FileDialogOptions::default()
                        };
                        tx.open_folder(options, |s: &mut State, picked, _| {
                            if let Ok(Some(path)) = picked {
                                s.add_project(path.to_string_lossy().into_owned());
                            }
                        });
                    },
                ),
            ),
        )
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Where things stand, the one action, and the three lists.
fn overview(s: &State, th: &Theme) -> El {
    let shell = &s.store.shell;
    // Each list keeps its threads' places in the shell: a place is the tie-break a stable sort by
    // time would keep, and tells in O(1) whether a thread is in another list. With 50,000 threads,
    // asking each list whether it held a thread cost seconds a redraw.
    let listed: Vec<(usize, &Thread)> = shell
        .threads
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            t.sidebar.shelf != ftll_protocol::Shelf::Archived && !s.sidebar.hidden.contains(&t.id)
        })
        .collect();
    // What waits on you, from the one source the rail's and the dock's badges read.
    let index = crate::sidebar::list::index(s);
    let mut waits_at = vec![false; shell.threads.len()];
    for &at in &index.waiting {
        if let Some(w) = waits_at.get_mut(at) {
            *w = true;
        }
    }
    let mut waiting: Vec<(usize, &Thread)> = index
        .waiting
        .iter()
        .filter_map(|&at| Some((at, shell.threads.get(at)?)))
        .collect();
    let swarms: Vec<&crate::sidebar::orchestrators::Orchestrator> =
        s.orchestrators.iter().filter(|o| o.waits()).collect();
    let waits = crate::sidebar::list::waiting_on_you(s);
    // A failed thread isn't waiting on you: its own group, outside the headline's count.
    let failed_ = |t: &Thread| Glance::of(t) == Some(Glance::Failed);
    let running_ = |t: &Thread| t.status == ThreadStatus::Running;
    let mut failed: Vec<(usize, &Thread)> = listed.iter().copied().filter(|(_, t)| failed_(t)).collect();
    let mut running: Vec<(usize, &Thread)> = listed.iter().copied().filter(|(_, t)| running_(t)).collect();
    let mut recent: Vec<(usize, &Thread)> = listed
        .iter()
        .copied()
        .filter(|&(at, t)| !waits_at[at] && !running_(t) && !failed_(t))
        .collect();
    // Newest first. Running is sorted whole (its machines are named in its order); the others
    // show their first few and a count, so only those few are put in order.
    let newest = |&(at, t): &(usize, &Thread)| (std::cmp::Reverse(t.updated_at), at);
    // Waiting keeps the Inbox's order between threads of the same time, as a stable sort does.
    waiting.sort_by_key(|(_, t)| std::cmp::Reverse(t.updated_at));
    running.sort_by_key(newest);
    for threads in [&mut failed, &mut recent] {
        if threads.len() > LISTED {
            threads.select_nth_unstable_by_key(LISTED - 1, newest);
        }
        let shown = threads.len().min(LISTED);
        threads[..shown].sort_by_key(newest);
    }
    let [waiting, running, failed, recent] =
        [waiting, running, failed, recent].map(|l| l.into_iter().map(|(_, t)| t).collect::<Vec<&Thread>>());
    // The machines the running threads are on, home first.
    // The other machines the running threads are on; this one goes without saying.
    let mut machines: Vec<String> = Vec::new();
    for t in &running {
        if let Some(name) = machine_of(s, t)
            && !machines.contains(&name)
        {
            machines.push(name);
        }
    }
    let headline = match (waits, running.len()) {
        (0, 0) => "All quiet".to_owned(),
        (0, n) => format!("{} working", plural(n, "agent", "agents")),
        (n, _) => format!("{n} waiting on you"),
    };
    let mut standing = Vec::new();
    if !running.is_empty() && !waiting.is_empty() {
        standing.push(format!("{} working", plural(running.len(), "agent", "agents")));
    }
    if !machines.is_empty() {
        standing.push(format!("on {}", machines.join(" and ")));
    }
    if standing.is_empty() {
        standing.push(format!(
            "{} in {}",
            plural(listed.len(), "thread", "threads"),
            plural(
                shell.projects.iter().filter(|p| !p.sidebar.archived).count(),
                "project",
                "projects"
            )
        ));
    }
    let head = col()
        .key("home-head")
        .w_full()
        .px(space::X2)
        .gap(space::X2)
        // Motion (A1): the headline's count rolls as things come to wait on you and are answered.
        .child(motion::count(th, "home-headline", headline, text::TITLE, th.ink))
        .child(
            text::para(th, standing.join(" · "), text::READ)
                .key("detail")
                .color(th.ink2),
        )
        .child(
            row().pt(space::X3).child(
                theme::button_keys(
                    th,
                    "home-new-thread",
                    "New thread",
                    Tone::Primary,
                    Keys::Text("⌘N"),
                )
                .on_press(|s: &mut State| s.new_thread_here()),
            ),
        );
    let now = s.sidebar.now();
    let mut list = col().key("empty").w_full().max_w(size::MEASURE).child(head);
    let sections: [(&str, &'static rune::Icon, &str, &[&Thread]); 4] = [
        ("home-waiting", &icon::INBOX, "Waiting on you", &waiting),
        ("home-running", &icon::SERVER, "Running", &running),
        ("home-failed", &icon::X, "Failed", &failed),
        ("home-recent", &icon::CLOCK, "Recent", &recent),
    ];
    for (key, glyph, name, threads) in sections {
        // Swarms that wait lead Waiting on you; its count is the badges' count.
        let swarm_rows = if key == "home-waiting" {
            swarms.as_slice()
        } else {
            &[]
        };
        if threads.is_empty() && swarm_rows.is_empty() {
            continue;
        }
        list = list.child(
            parts::pane_heading(th, key, glyph, name, Some(threads.len() + swarm_rows.len())).mt(space::X8),
        );
        for swarm in swarm_rows {
            list = list.child(swarm_row(th, swarm));
        }
        for thread in threads.iter().take(LISTED) {
            list = list.child(row_for(s, th, thread, now));
        }
        if threads.len() > LISTED {
            list = list.child(
                row().w_full().min_h(size::ROW).px(space::X2).center_y().child(
                    text::line(
                        th,
                        format!("{} more in the sidebar", threads.len() - LISTED),
                        text::UI,
                    )
                    .color(th.ink3),
                ),
            );
        }
    }
    list
}

/// A swarm that waits on you: its name with the waiting mark, then why. Opens its page.
fn swarm_row(th: &Theme, swarm: &crate::sidebar::orchestrators::Orchestrator) -> El {
    let project = ftll_protocol::ProjectId(swarm.id.clone());
    let why = if swarm.paused {
        "Swarm · paused".to_owned()
    } else {
        format!("Swarm · {} waiting on you", swarm.waiting)
    };
    // Motion (A1): a swarm that starts waiting on you rises into the list.
    motion::hover(
        motion::enter(parts::two_line_row(
            th,
            &format!("home-swarm-{}", swarm.id),
            &swarm.name,
            Some(Status::Waiting),
            text::clipped(th, why, text::FIGURE).color(th.ink3),
            None,
        ))
        .role("button")
        .label(swarm.name.clone())
        .hit(),
        th.hover,
    )
    .on_press(move |s: &mut State| s.open_hub(project.clone()))
}

/// A thread's row: its title with its state mark at the right, then its project, what it needs or
/// where it runs, and how long ago at the right end. Opens it.
fn row_for(s: &State, th: &Theme, thread: &Thread, now: i64) -> El {
    let glance = Glance::of(thread);
    let status = match glance {
        Some(g) if g.waits() => Some(Status::Waiting),
        Some(Glance::Failed) => Some(Status::Failed),
        _ if thread.status == ThreadStatus::Running => Some(Status::Running),
        _ => None,
    };
    let project = s
        .store
        .shell
        .projects
        .iter()
        .find(|p| p.id == thread.project)
        .map_or_else(|| "Scratch".to_owned(), |p| p.name.clone());
    let mut meta = vec![project];
    if let Some(words) = glance.and_then(Glance::words) {
        meta.push(words.to_owned());
    } else if thread.status == ThreadStatus::Running {
        meta.push(match machine_of(s, thread) {
            Some(m) => format!("working on {m}"),
            None => "working".into(),
        });
    }
    let id = thread.id.clone();
    // Motion (A1): a thread rises into its group (waiting, running, failed) as its state moves it.
    motion::hover(
        motion::enter(parts::two_line_row(
            th,
            &format!("home-thread-{}", thread.id),
            &thread.title,
            status,
            text::clipped(th, meta.join(" · "), text::FIGURE).color(th.ink3),
            Some(ago(now, thread.updated_at)),
        ))
        .role("button")
        .label(thread.title.clone())
        .hit(),
        th.hover,
    )
    .on_press(move |s: &mut State| s.open_thread(id.clone()))
}

/// The machine a thread runs on, when it isn't this one.
fn machine_of(s: &State, thread: &Thread) -> Option<String> {
    let machine = thread.machine.as_ref()?;
    match crate::machines::home(s) {
        Some(home) if home == machine => None,
        _ => Some(crate::machines::name_of(s, machine)),
    }
}
