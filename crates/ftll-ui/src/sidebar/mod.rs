//! The sidebar: projects, their threads, and adding a project.

use ftll_protocol::{Project, Thread, ThreadStatus};
use rune::tok::{radius, type_};
use rune::{El, FileDialogOptions, ScrollSpec, Tx, col, row, text, text_input};

use crate::app::State;
use crate::theme::{self, Palette, Tone};

pub fn view(s: &State, p: &Palette) -> El {
    let mut list = col().key("projects").w_full().gap(14.0);
    if s.store.shell.seq.is_some() && s.store.shell.projects.is_empty() {
        list = list.child(
            text("Add a project folder to start a thread in it.")
                .key("no-projects")
                .font(type_::BODY)
                .color(p.muted)
                .wrap(),
        );
    }
    for project in &s.store.shell.projects {
        list = list.child(project_group(s, p, project));
    }
    col()
        .key("sidebar")
        .w(theme::SIDEBAR_WIDTH)
        .h_full()
        .fill(p.sidebar)
        .border(1.0, p.border)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .w_full()
                .pt(40.0)
                .px(12.0)
                .pb(12.0)
                .gap(10.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(text("Projects").font(type_::SECTION).color(p.muted))
                .child(list),
        )
        .child(add_project(s, p))
}

fn project_group(s: &State, p: &Palette, project: &Project) -> El {
    let id = project.id.clone();
    let header = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .child(
                    text(project.name.clone())
                        .font(type_::TITLE)
                        .color(p.text)
                        .truncate(),
                )
                .child(
                    text(project.path.clone())
                        .font(type_::LABEL)
                        .color(p.muted)
                        .truncate(),
                ),
        )
        .child(
            theme::button(p, &format!("new-thread-{}", project.id), "New", Tone::Plain)
                .on_press(move |s: &mut State| s.new_thread(id.clone())),
        );
    let mut threads = col().w_full().gap(1.0);
    for thread in s.store.shell.threads_in(&project.id) {
        threads = threads.child(thread_row(s, p, thread));
    }
    col()
        .key(format!("project-{}", project.id))
        .w_full()
        .gap(6.0)
        .child(header)
        .child(threads)
}

fn thread_row(s: &State, p: &Palette, thread: &Thread) -> El {
    let selected = s.selected.as_ref() == Some(&thread.id);
    let id = thread.id.clone();
    let status = match thread.status {
        ThreadStatus::Running => p.running,
        ThreadStatus::Idle => p.control,
    };
    row()
        .key(format!("thread-{}", thread.id))
        .role("button")
        .label(thread.title.clone())
        .focusable(true)
        .w_full()
        .h(theme::ROW_HEIGHT)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(radius::SM)
        .fill(if selected { p.card } else { p.sidebar })
        .hover_fill(p.hover)
        .on_press(move |s: &mut State| s.select(id.clone()))
        .child(theme::dot(status))
        .child(
            text(thread.title.clone())
                .font(type_::BODY)
                .color(if selected { p.text } else { p.muted })
                .truncate(),
        )
}

/// A path field, a native folder picker, and Add. The picker only names a folder; the daemon
/// checks it and owns it from there.
fn add_project(s: &State, p: &Palette) -> El {
    let field = text_input(&s.project_path, type_::BODY)
        .key("project-path")
        .label("Project folder")
        .placeholder("/path/to/project", p.muted)
        .color(p.text)
        .single_line()
        .w_full()
        .h(30.0)
        .px(8.0)
        .py(6.0)
        .radius(radius::SM)
        .fill(p.card)
        .on_edit(|s: &mut State| &mut s.project_path)
        .on_submit(|s: &mut State, _| s.add_typed_project());
    let browse = theme::button(p, "browse-project", "Choose folder…", Tone::Plain).on_press_tx(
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
    );
    let add =
        theme::button(p, "add-project", "Add", Tone::Primary).on_press(|s: &mut State| s.add_typed_project());
    col()
        .key("add-project-panel")
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .border(1.0, p.border)
        .child(text("Add project").font(type_::SECTION).color(p.muted))
        .child(field)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(browse)
                .child(row().grow(1.0))
                .child(add),
        )
}
