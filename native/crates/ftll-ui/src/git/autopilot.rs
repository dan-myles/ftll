//! The header and PR tab share the last status the Construct confirmed. A local
//! edit belongs to the thread and PR that opened it, including while switching tabs.

use super::actions_view::{fact, facts};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{self, Status, Theme, icon, parts, parts::Tone, space, text};
use ftll_protocol::autopilot::{self as ap, State as Phase};
use ftll_protocol::{Command, Reply, RequestId, ThreadId};
use rune::{El, col, el, row};

#[derive(Debug, Default)]
pub struct Controls {
    loading: Option<(ThreadId, u64, RequestId)>,
    draft: Option<ap::Status>,
    expanded: Option<(ThreadId, i64)>,
}

pub fn status<'a>(s: &'a State, thread: &ThreadId) -> Option<&'a ap::Status> {
    let rows = &s.store.hubs.autopilot;
    rows.binary_search_by(|v| v.thread.as_str().cmp(thread.as_str()))
        .ok()
        .map(|i| &rows[i])
}

fn selected(s: &State) -> Option<&ap::Status> {
    let number = s.thread_pr()?.number;
    status(s, s.selected.as_ref()?).filter(|v| v.number == number)
}

fn matches(s: &State, draft: &ap::Status) -> bool {
    s.selected.as_ref() == Some(&draft.thread)
        && s.thread_pr()
            .is_some_and(|pr| pr.number == draft.number && pr.state.is_open())
}

pub fn active(s: &State) -> bool {
    selected(s).is_some()
}

pub fn eligible(s: &State) -> bool {
    let Some(thread) = s.selected.as_ref().and_then(|id| s.store.shell.thread(id)) else {
        return false;
    };
    let Some(repo) = s
        .store
        .shell
        .projects
        .iter()
        .find(|p| p.id == thread.project)
        .and_then(|p| p.repo.as_ref())
    else {
        return false;
    };
    thread.sidebar.shelf.is_open()
        && repo.parts().0 == "github.com"
        && s.thread_pr().is_some_and(|p| {
            p.state.is_open()
                && !p.watch
                && p.url
                    .eq_ignore_ascii_case(&format!("https://{repo}/pull/{}", p.number))
        })
}

pub fn mark(phase: Phase) -> Status {
    match phase {
        Phase::NeedsYou => Status::Waiting,
        Phase::Working => Status::Running,
        Phase::Waiting => Status::Online,
        Phase::Ready => Status::Done,
        Phase::Paused => Status::Offline,
        Phase::Off => Status::Idle,
    }
}

fn label(v: &ap::Status) -> &'static str {
    match v.state {
        Phase::NeedsYou => "Needs you",
        Phase::Working => "Working",
        Phase::Waiting if v.summary.contains("GitHub") => "Waiting for GitHub",
        Phase::Waiting if v.summary == "Waiting on CI" || v.summary == "Running checks again" => {
            "Waiting on CI"
        }
        Phase::Waiting => "Waiting",
        Phase::Ready => "Ready for review",
        Phase::Paused => "Paused",
        Phase::Off => "Off",
    }
}

pub fn toggle(s: &mut State) {
    if !eligible(s) {
        return;
    }
    let active = selected(s).is_some();
    s.git.actions.autopilot.draft = None;
    s.git.actions.autopilot.loading = None;
    s.pr_change(|thread| {
        Command::Autopilot(if active {
            ap::Command::Off { thread }
        } else {
            ap::Command::On { thread }
        })
    });
}

fn pause(s: &mut State) {
    let Some(v) = selected(s) else { return };
    let resume = v.paused;
    if v.globally_paused || v.chief_paused {
        return;
    }
    s.pr_change(|thread| {
        Command::Autopilot(if resume {
            ap::Command::On { thread }
        } else {
            ap::Command::Pause { thread }
        })
    });
}

fn settings(s: &mut State) {
    if s.git
        .actions
        .autopilot
        .draft
        .as_ref()
        .is_some_and(|d| matches(s, d))
    {
        s.git.actions.autopilot.draft = None;
        return;
    }
    let Some(thread) = s.selected.clone() else { return };
    let Some(number) = s.thread_pr().map(|p| p.number) else {
        return;
    };
    if let Some(v) = selected(s) {
        s.git.actions.autopilot.draft = Some(v.clone());
        return;
    }
    if let Some(request) = s.sidebar_send(Command::Autopilot(ap::Command::Status {
        thread: thread.clone(),
    })) {
        s.git.actions.autopilot.loading = Some((thread, number, request));
    }
}

pub fn replied(s: &mut State, id: &RequestId, reply: &Result<&Reply, String>) {
    let Some((thread, number, request)) = &s.git.actions.autopilot.loading else {
        return;
    };
    if request != id {
        return;
    }
    if let Err(reason) = reply
        && s.selected.as_ref() == Some(thread)
        && s.thread_pr().is_some_and(|p| p.number == *number)
    {
        s.notice = Some(reason.clone());
    }
    if let Ok(Reply::Autopilot(ap::Reply::Status(v))) = reply
        && &v.thread == thread
        && v.number == *number
        && matches(s, v)
    {
        s.git.actions.autopilot.draft = Some(*v.clone());
    }
    s.git.actions.autopilot.loading = None;
}

fn edit(s: &mut State, change: impl FnOnce(&mut ap::Status)) {
    if let Some(d) = s.git.actions.autopilot.draft.as_mut() {
        change(d)
    }
}

fn save(s: &mut State) {
    let Some(v) = s.git.actions.autopilot.draft.take().filter(|v| matches(s, v)) else {
        return;
    };
    s.pr_change(|thread| {
        Command::Autopilot(ap::Command::Configure {
            thread,
            limits: v.limits,
            merge_when_ready: v.merge_when_ready,
            personal: v.personal,
        })
    });
}

fn stepper(th: &Theme, key: &str, value: String, less: fn(&mut State), more: fn(&mut State)) -> El {
    row()
        .center_y()
        .gap(space::X2)
        .child(theme::button(th, &format!("{key}-less"), "−", Tone::Quiet).on_press(less))
        .child(text::line(th, value, text::FIGURE).color(th.ink))
        .child(theme::button(th, &format!("{key}-more"), "+", Tone::Quiet).on_press(more))
}

fn options(th: &Theme, v: &ap::Status, admin: bool) -> El {
    let attempts = stepper(
        th,
        "ap-attempts",
        v.limits.attempts.to_string(),
        |s| {
            edit(s, |d| {
                d.limits.attempts = d.limits.attempts.saturating_sub(1).max(1)
            })
        },
        |s| edit(s, |d| d.limits.attempts = (d.limits.attempts + 1).min(5)),
    );
    let budget = stepper(
        th,
        "ap-budget",
        format!("{}k", v.limits.tokens / 1000),
        |s| {
            edit(s, |d| {
                d.limits.tokens = d.limits.tokens.saturating_sub(50_000).max(50_000)
            })
        },
        |s| edit(s, |d| d.limits.tokens = (d.limits.tokens + 50_000).min(2_000_000)),
    );
    let global = v.globally_paused;
    let personal = parts::switch(th, "ap-personal", v.personal)
        .label(th.tr("Allow rebases on my private branch"))
        .on_press(|s: &mut State| edit(s, |d| d.personal = !d.personal));
    let merge = parts::switch(th, "ap-merge", v.merge_when_ready)
        .label(th.tr("Merge when ready in this repository"))
        .on_press(|s: &mut State| edit(s, |d| d.merge_when_ready = !d.merge_when_ready));
    let pause_all = theme::button(
        th,
        "ap-global",
        if global {
            th.tr("Resume everywhere")
        } else {
            th.tr("Pause everywhere")
        },
        Tone::Quiet,
    )
    .on_press(move |s: &mut State| {
        s.git.actions.autopilot.draft = None;
        s.pr_change(|_| Command::Autopilot(ap::Command::PauseAll { paused: !global }));
    });
    let mut rows = vec![
        fact(th, "ap-attempts", th.tr("Attempts per cause"), attempts),
        fact(th, "ap-budget", th.tr("Token budget"), budget),
        fact(th, "ap-personal-row", th.tr("My private branch"), personal),
        fact(th, "ap-merge-row", th.tr("Merge when ready"), merge),
        text::para(th, th.tr("Merging applies to this repository. GitHub still enforces its reviews and checks. Only mark a branch private if nobody else pushes to it."), text::UI).color(th.ink2).padding(space::X3),
    ];
    if !admin {
        rows = rows.into_iter().map(|row| row.disabled(true)).collect();
        rows.push(
            text::para(th, th.tr("Only an admin can change these settings."), text::UI)
                .color(th.ink2)
                .padding(space::X3),
        );
    }
    rows.push(
        row()
            .w_full()
            .padding(space::X2)
            .center_y()
            .gap(space::X2)
            .child(pause_all)
            .child(el().grow(1.))
            .children(
                admin.then(|| theme::button(th, "ap-save", th.tr("Save"), Tone::Primary).on_press(save)),
            ),
    );
    facts(th, "ap-settings-card", rows)
}

pub(super) fn settings_panel(s: &State, th: &Theme) -> Option<El> {
    let v = s
        .git
        .actions
        .autopilot
        .draft
        .as_ref()
        .filter(|v| matches(s, v) && eligible(s))?;
    let admin = s.store.fleet.as_ref().is_some_and(|f| f.admin);
    Some(
        col()
            .w_full()
            .gap(space::X4)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(text::line(th, th.tr("Autopilot"), ftll_design::theme::brand::TITLE).color(th.ink))
                    .child(el().grow(1.))
                    .child(theme::button(th, "ap-settings", th.tr("Cancel"), Tone::Quiet).on_press(settings)),
            )
            .child(options(th, v, admin)),
    )
}

/// The hub and queue arrive independently. Never open the previous link's card
/// while the Construct catches up with a relink.
fn decision(s: &State) -> Option<&str> {
    use ftll_protocol::queue::Evidence;
    let pr = s.thread_pr()?;
    let thread = s.selected.as_ref()?;
    let entry = s.store.queue.as_ref()?.entries.iter().find(|entry| {
        entry.key.starts_with("autopilot:")
            && entry.thread.as_ref() == Some(thread)
            && entry.decision_card.as_ref().is_some_and(|card| {
                card.links
                    .iter()
                    .any(|link| matches!(link, Evidence::Web {url, ..} if url.eq_ignore_ascii_case(&pr.url)))
            })
    })?;
    Some(&entry.key)
}

pub fn panel(s: &State, th: &Theme) -> Option<El> {
    if !eligible(s) {
        return None;
    }
    let current = selected(s);

    let mut rows = vec![
        row()
            .w_full()
            .padding(space::X3)
            .gap(space::X2)
            .center_y()
            .child(text::line(th, th.tr("Autopilot"), text::UI_STRONG).color(th.ink))
            .child(el().grow(1.0))
            .child(theme::button(th, "ap-settings", th.tr("Settings"), Tone::Quiet).on_press(settings))
            .child(
                parts::switch(th, "ap-switch", current.is_some())
                    .label(th.tr("Autopilot"))
                    .on_press(toggle),
            ),
    ];
    if let Some(v) = current {
        let mut controls = row()
            .w_full()
            .center_y()
            .gap(space::X2)
            .px(space::X3)
            .py(space::X2)
            .child(parts::mark(th, mark(v.state)))
            .child(text::line(th, th.tr(label(v)), text::UI).color(th.ink))
            .children((v.checks > 0).then(|| {
                text::line(
                    th,
                    localized!(th, "{} of {} passed", "{} de {} pasaron", v.passed, v.checks),
                    text::FIGURE,
                )
                .color(th.ink2)
            }))
            .child(el().grow(1.0));
        if !v.chief_paused && !v.globally_paused {
            controls = controls.child(
                theme::button(
                    th,
                    "ap-pause",
                    if v.paused { th.tr("Resume") } else { th.tr("Pause") },
                    Tone::Quiet,
                )
                .on_press(pause),
            );
        }
        rows.push(controls);
        if let (Some(a), Some(b)) = (v.ahead, v.behind) {
            let risk = if v.conflicts {
                th.tr("Conflicts")
            } else if v.risky {
                th.tr("Needs review")
            } else {
                th.tr("No conflicts")
            };
            rows.push(fact(
                th,
                "ap-branch",
                risk,
                text::line(th, format!("{a} ahead · {b} behind"), text::FIGURE).color(th.ink2),
            ));
        }
        if let Some(key) = decision(s) {
            let key = key.to_owned();
            rows.push(row().w_full().padding(space::X2).child(el().grow(1.)).child(
                theme::button(th, "ap-decision", th.tr("Review decision"), Tone::Secondary).on_press(
                    move |s: &mut State| {
                        if decision(s) == Some(key.as_str()) {
                            s.open_entry(key.clone());
                        }
                    },
                ),
            ));
        } else if v.summary != label(v) {
            rows.push(
                text::para(th, v.summary.clone(), text::FIGURE)
                    .color(th.ink2)
                    .padding(space::X3),
            );
        }
    } else {
        rows.push(
            text::para(
                th,
                th.tr("Fix failed checks, address feedback and stop at review by default."),
                text::FIGURE,
            )
            .color(th.ink2)
            .padding(space::X3),
        );
    }
    Some(facts(th, "ap-panel", rows))
}

pub fn activity(s: &State, th: &Theme) -> Option<El> {
    let v = selected(s)?;
    if v.history.is_empty() {
        return None;
    }
    let mut out = col()
        .key("autopilot-activity")
        .w_full()
        .pt(space::X3)
        .gap(space::X1);
    for item in &v.history {
        let id = (v.thread.clone(), item.at);
        let open = s.git.actions.autopilot.expanded.as_ref() == Some(&id);
        let key = format!("ap-activity-{}", item.at);
        let line = row()
            .key(key)
            .w_full()
            .role("button")
            .focusable(true)
            .hit()
            .center_y()
            .gap(space::X2)
            .py(space::X1)
            .child(icon::small(
                if open {
                    &icon::CHEVRON_DOWN
                } else {
                    &icon::CHEVRON_RIGHT
                },
                th.ink3,
            ))
            .child(parts::mark(th, Status::Done))
            .child(
                text::clipped(th, item.summary.clone(), text::UI)
                    .color(th.ink2)
                    .shrink(),
            )
            .child(el().grow(1.0))
            .child(text::caption(th, crate::sidebar::threads::clock(item.at)))
            .on_press(move |s: &mut State| s.git.actions.autopilot.expanded = (!open).then(|| id.clone()));
        out = out.child(line);
        if open && let Some(oid) = &item.commit {
            out = out.child(
                text::para(
                    th,
                    format!("Autopilot · {}", oid.chars().take(10).collect::<String>()),
                    text::FIGURE,
                )
                .key("ap-commit")
                .color(th.ink3)
                .pl(space::X5),
            );
        }
    }
    Some(out)
}

pub mod scenes {
    use super::*;
    use crate::git::actions_scenes;
    use ftll_protocol::git::PrChecks;

    pub fn off(s: &mut State) {
        actions_scenes::pr_tab(s);
        actions_scenes::github(s);
        s.store.fleet.get_or_insert_with(Default::default).admin = true;
        actions_scenes::link(s, Some(actions_scenes::pr(PrChecks::Failing, false)));
    }

    fn show(s: &mut State, state: Phase, summary: &str) {
        off(s);
        let thread = s.selected.clone().unwrap();
        let ready = state == Phase::Ready;
        let checks = if ready {
            PrChecks::Passing
        } else {
            PrChecks::Pending
        };
        let mut pr = actions_scenes::pr(checks, false);
        pr.review = ftll_protocol::git::PrReview::default();
        actions_scenes::link(s, Some(pr));
        let history = [
            ("Fixed the failing test", "8b11c03"),
            ("Addressed two review comments", "ba24bf2"),
            ("Rebased onto main", "294de3a"),
        ]
        .into_iter()
        .enumerate()
        .map(|(n, (summary, oid))| ap::Activity {
            at: 1_791_821_520_000 + n as i64 * 180_000,
            summary: summary.into(),
            commit: Some(oid.into()),
        })
        .collect();
        s.store.hubs.autopilot = vec![ap::Status {
            thread,
            number: 128,
            state,
            summary: summary.into(),
            limits: Default::default(),
            spent: 38_500,
            turns: 3,
            personal: true,
            history,
            merge_when_ready: false,
            globally_paused: false,
            chief_paused: false,
            paused: state == Phase::Paused,
            observed: Some(1_791_822_000_000),
            ahead: Some(3),
            behind: Some(0),
            conflicts: false,
            risky: state == Phase::NeedsYou,
            passed: if ready { 8 } else { 7 },
            checks: 8,
        }];
    }
    pub fn working(s: &mut State) {
        show(s, Phase::Working, "Checking the proposed fix before pushing")
    }
    pub fn waiting(s: &mut State) {
        show(s, Phase::Waiting, "Running checks again")
    }
    pub fn needs_you(s: &mut State) {
        use ftll_protocol::queue::{Decision, Evidence, Kind, OptionChange, Queue};
        show(s, Phase::NeedsYou, "Review the open decisions in Construct");
        let mut entry = crate::queue::scenes::entry(
            "autopilot:workflow",
            Kind::Notice,
            2,
            "Allow this change to PR #128?",
        );
        entry.thread = s.selected.clone();
        entry.options = vec!["Keep on hold".into(), "Check again".into(), ap::ALLOW.into()];
        entry.recommended = Some(0);
        entry.decision_card = Some(Box::new(Decision {
            question: entry.title.clone(),
            context: "ftll/outbox-answers into main. 1 of 3 attempts, 38,500 of 300,000 tokens.".into(),
            links: vec![
                Evidence::Source {
                    label: "Thread that owns the pull request".into(),
                },
                Evidence::Web {
                    label: "Pull request #128".into(),
                    url: s.thread_pr().unwrap().url.clone(),
                },
            ],
            options: vec![
                OptionChange {
                    label: entry.options[0].clone(),
                    consequence: "Leave the workflow unchanged. Other fixes can continue.".into(),
                    diagram: None,
                },
                OptionChange {
                    label: entry.options[1].clone(),
                    consequence: "Read GitHub again without granting access or resetting attempts.".into(),
                    diagram: None,
                },
                OptionChange {
                    label: entry.options[2].clone(),
                    consequence: "Pushes this exact change to #128 after checks pass. Later changes to workflows still ask.".into(),
                    diagram: None,
                },
            ],
            recommendation: Some(entry.options[0].clone()),
            why_human: "The fix changes a workflow. Only you can decide which checks this repository runs."
                .into(),
        }));
        crate::queue::scenes::with_queue(
            s,
            Queue {
                entries: vec![entry],
                total: 1,
                ..Default::default()
            },
        );
    }
    pub fn review(s: &mut State) {
        needs_you(s);
        s.open_entry(decision(s).unwrap().to_owned());
        crate::queue::scenes::workflow_diff(s);
    }
    pub fn paused(s: &mut State) {
        show(s, Phase::Paused, "The branch stays as it is until you resume.")
    }
    pub fn ready(s: &mut State) {
        show(s, Phase::Ready, "Auto-merge is off.")
    }
    pub fn options(s: &mut State) {
        working(s);
        settings(s);
    }
}
