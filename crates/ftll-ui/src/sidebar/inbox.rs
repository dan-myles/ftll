//! The Inbox view: everything waiting on you, across projects and swarms. Swarms with steps that
//! wait come first, then the threads that wait on you or failed, under the same project headers
//! as the Threads view (a row never names its project), newest first within each.

use std::rc::Rc;

use ftll_protocol::ThreadId;
use rune::{El, col};

use super::{Layout, orchestrators, projects, threads};
use crate::app::State;
use crate::copy;
use crate::theme::{Theme, space, text};

/// The Inbox's list.
pub fn view(s: &State, th: &Theme, layout: &Layout) -> El {
    let swarms = orchestrators::rows(s, th, |o| o.waiting > 0 || o.paused);
    let none: Rc<[ThreadId]> = Rc::from([]);
    let mut list = col().key("inbox").w_full();
    if swarms.is_empty() && layout.inbox.is_empty() {
        return list.child(
            text::para(th, "Nothing waits on you.", text::UI)
                .key("inbox-empty")
                .color(th.ink3)
                .px(space::X2)
                .pt(space::X2),
        );
    }
    if !swarms.is_empty() {
        list = list.child(
            col()
                .key("inbox-swarms")
                .w_full()
                .child(orchestrators::heading(th, copy::ORCHESTRATORS_TITLE))
                .children(swarms),
        );
    }
    // The threads, a section per project, in the Layout's order.
    let mut at = 0;
    while at < layout.inbox.len() {
        let project = &layout.inbox[at].project;
        let run = layout.inbox[at..]
            .iter()
            .take_while(|t| &t.project == project)
            .count();
        let threads = &layout.inbox[at..at + run];
        let name = s
            .store
            .shell
            .projects
            .iter()
            .find(|p| &p.id == project && !p.sidebar.scratch)
            .map_or_else(|| "Scratch".to_owned(), |p| p.name.clone());
        list = list.child(
            col()
                .key(format!("inbox-project-{project}"))
                .w_full()
                .mt(space::X3)
                .child(projects::section_header(
                    th,
                    &format!("inbox-header-{project}"),
                    &name,
                    run,
                ))
                .children(threads.iter().map(|t| threads::row_for(s, th, t, &none, 0))),
        );
        at += run;
    }
    list
}
