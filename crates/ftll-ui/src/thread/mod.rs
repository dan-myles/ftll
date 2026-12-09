//! The selected thread: its title, transcript and composer.

mod items;

use ftll_protocol::ThreadStatus;
use rune::tok::type_;
use rune::{El, ScrollSpec, col, row, text};

use crate::app::State;
use crate::composer;
use crate::theme::{self, Palette};

pub fn view(s: &State, p: &Palette) -> El {
    let Some(id) = &s.selected else {
        return empty(s, p);
    };
    let title = s
        .thread()
        .map(|v| v.thread.title.clone())
        .or_else(|| s.store.shell.thread(id).map(|t| t.title.clone()))
        .unwrap_or_default();
    let status = if s.running() {
        ThreadStatus::Running
    } else {
        ThreadStatus::Idle
    };
    let header = row()
        .key("thread-header")
        .w_full()
        .h(44.0)
        .px(20.0)
        .gap(8.0)
        .center_y()
        .border(1.0, p.border)
        .child(
            text(title)
                .key("thread-title")
                .font(type_::TITLE)
                .color(p.text)
                .truncate(),
        )
        .children((status == ThreadStatus::Running).then(|| {
            row()
                .gap(6.0)
                .center_y()
                .child(theme::dot(p.running))
                .child(text("Working").font(type_::LABEL).color(p.muted))
        }));

    let mut transcript = col()
        .key("transcript-items")
        .w_full()
        .max_w(theme::TRANSCRIPT_WIDTH)
        .gap(14.0);
    match s.thread() {
        Some(view) if view.items.is_empty() => {
            transcript = transcript.child(
                text("Send a message to start.")
                    .key("transcript-empty")
                    .font(type_::BODY)
                    .color(p.muted),
            );
        }
        Some(view) => {
            for item in &view.items {
                transcript = transcript.child(items::view(item, p));
            }
        }
        None => {
            transcript = transcript.child(text("Loading…").font(type_::BODY).color(p.muted));
        }
    }
    col()
        .key("thread")
        .grow(1.0)
        .shrink()
        .w_full()
        .child(header)
        .child(
            col()
                .key("transcript")
                .grow(1.0)
                .shrink()
                .w_full()
                .px(24.0)
                .py(20.0)
                .items_center()
                .scroll(ScrollSpec { stick_bottom: true })
                .child(transcript),
        )
        .child(
            col()
                .w_full()
                .px(24.0)
                .pb(20.0)
                .items_center()
                .child(composer::view(s, p)),
        )
}

fn empty(s: &State, p: &Palette) -> El {
    let detail = if s.store.shell.projects.is_empty() {
        "Add a project folder in the sidebar, then start a thread in it."
    } else {
        "Pick a thread, or press New beside a project."
    };
    col()
        .key("empty")
        .grow(1.0)
        .w_full()
        .center()
        .gap(8.0)
        .child(
            text(crate::APP_NAME)
                .key("title")
                .font(type_::TITLE)
                .color(p.text),
        )
        .child(text(detail).key("detail").font(type_::BODY).color(p.muted))
}
