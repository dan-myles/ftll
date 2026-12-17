//! Context menus for a thread and a project, and the delete confirmation.

use crate::i18n::Translate;
use ftll_protocol::{Shelf, ThreadId, ThreadStatus, TurnItemBody};
use rune::{El, Tx, col, row};

use super::{MenuPage, Target};
use crate::app::State;
use crate::appearance::{CONFIRM_GLASS, MENU_GLASS};
use crate::theme::{Theme, glass, icon, motion, text};
use crate::widgets::{self, Entry, Question};

fn close(s: &mut State) {
    s.sidebar.menu = None;
}

fn thread_entries(s: &State, id: &ftll_protocol::ThreadId, page: MenuPage) -> Vec<Entry<State>> {
    let Some(thread) = s.store.shell.thread(id) else {
        return Vec::new();
    };
    let id = id.clone();
    let with = |f: fn(&mut State, ftll_protocol::ThreadId)| {
        let id = id.clone();
        move |s: &mut State, _: &mut Tx| f(s, id.clone())
    };
    if page == MenuPage::Snooze {
        let mut entries = vec![Entry::Heading(s.tr("Snooze until…").into())];
        for (key, label, hours) in [
            ("snooze-1h", s.tr("In 1 hour"), Some(1)),
            ("snooze-3h", s.tr("In 3 hours"), Some(3)),
            ("snooze-1d", s.tr("Tomorrow"), Some(24)),
            ("snooze-1w", s.tr("Next week"), Some(24 * 7)),
            ("snooze-forever", s.tr("Until I wake it"), None),
        ] {
            let id = id.clone();
            entries.push(Entry::item(key, label, move |s: &mut State, _: &mut Tx| {
                s.snooze(id.clone(), hours);
            }));
        }
        // Organize (N1): a time the user types.
        entries.push(Entry::Separator);
        entries.push(Entry::item(
            "snooze-custom",
            s.tr("Custom…"),
            with(State::ask_custom_snooze),
        ));
        return entries;
    }
    let shelf = thread.sidebar.shelf;
    // Palette, keys and notifications: each hint is the keys its action has now.
    let keys = |id: &str, entry: Entry<State>| match s.keys.label(id) {
        Some(label) => entry.hint(&label),
        None => entry,
    };
    let older = thread.sidebar.can.predates_forks;
    let marked = |entry: Entry<State>, glyph| if older { entry.glyph(glyph) } else { entry };
    let mut entries = vec![
        keys(
            "thread.pin",
            marked(
                Entry::item(
                    "menu-pin",
                    if shelf == Shelf::Pinned {
                        localized!(s, "Unpin thread", "Desfijar hilo")
                    } else {
                        localized!(s, "Pin thread", "Fijar hilo")
                    },
                    with(State::toggle_pin),
                ),
                &icon::CLOCK,
            ),
        ),
        keys(
            "thread.rename",
            marked(
                Entry::item(
                    "menu-rename",
                    if older {
                        s.tr("Rename").to_owned()
                    } else {
                        localized!(s, "Rename…", "Cambiar nombre…")
                    },
                    with(State::ask_rename),
                ),
                &icon::FILE_TEXT,
            ),
        ),
    ];
    if older {
        let link = crate::organize::thread_link(&id);
        entries.push(
            Entry::item(
                "menu-copy-link",
                s.tr("Copy link"),
                move |_: &mut State, tx: &mut Tx| tx.copy(link.clone()),
            )
            .glyph(&icon::LINK),
        );
        entries.push(Entry::Separator);
        entries.push(Entry::Disabled {
            key: "fork-unavailable".into(),
            label: localized!(s, "Fork unavailable", "Bifurcación no disponible"),
            why: s.tr(crate::sidebar::PREDATES_FORKS).into(),
        });
    }
    // Thread groups (N1): join one (or move to another), or leave it.
    let group = Entry::item(
        "menu-group",
        if thread.group.is_some() {
            s.tr("Move to group…")
        } else {
            s.tr("Add to group…")
        },
        with(State::ask_group),
    )
    .hint("›");
    let snooze = match shelf {
        Shelf::Snoozed { .. } => Entry::item("menu-wake", s.tr("Wake"), {
            let id = id.clone();
            move |s: &mut State, _: &mut Tx| s.shelve(id.clone(), Shelf::Active)
        }),
        _ => Entry::item("menu-snooze", s.tr("Snooze"), |s: &mut State, _: &mut Tx| {
            if let Some(menu) = &mut s.sidebar.menu {
                menu.page = MenuPage::Snooze;
            }
        })
        .hint("›")
        .keep_open(),
    };
    // Copy has its own page, including the latest response.
    let copy = Entry::item("menu-copy", s.tr("Copy"), |s: &mut State, _: &mut Tx| {
        if let Some(menu) = &mut s.sidebar.menu {
            menu.page = MenuPage::Copy;
        }
    })
    .hint("›")
    .keep_open();
    let mut organization = vec![group, snooze, copy];
    let window = Entry::item("menu-popout", s.tr("Open in new window"), with(State::pop_out));
    if !older {
        entries.append(&mut organization);
        entries.push(Entry::Separator);
        entries.push(window);
        if thread.sidebar.can.fork {
            entries.push(Entry::item(
                "menu-fork",
                s.tr("Fork from here"),
                with(|s, id| s.fork_thread(id, None)),
            ));
        }
    } else {
        organization.push(window);
    }
    entries.push(Entry::Separator);
    entries.push(if shelf == Shelf::Archived {
        Entry::item("menu-unarchive", s.tr("Unarchive"), with(State::ask_restore))
    } else {
        keys(
            "thread.archive",
            marked(
                Entry::item("menu-archive", s.tr("Archive thread"), with(State::ask_archive)),
                &icon::FOLDER,
            ),
        )
    });
    entries.push(Entry::Separator);
    entries.append(&mut organization);
    if thread.sidebar.can.generate_title {
        entries.push(Entry::item(
            "menu-regenerate",
            s.tr("Regenerate title"),
            with(State::regenerate_title),
        ));
    }
    entries.push(if thread.sidebar.unread {
        Entry::item("menu-read", s.tr("Mark as read"), with(State::mark_read))
    } else {
        Entry::item("menu-unread", s.tr("Mark as unread"), with(State::mark_unread))
    });
    if matches!(thread.status, ThreadStatus::Interrupted | ThreadStatus::Failed) {
        entries.push(Entry::item("menu-resume", s.tr("Resume"), with(State::resume)));
    }
    entries.push(keys(
        "thread.settle",
        Entry::item(
            "menu-settle",
            if shelf == Shelf::Settled {
                s.tr("Unsettle")
            } else {
                s.tr("Settle")
            },
            with(State::toggle_settle),
        ),
    ));
    if thread.group.is_some() {
        entries.push(Entry::item(
            "menu-group-leave",
            s.tr("Remove from group"),
            with(State::leave_group),
        ));
    }
    entries.push(Entry::item(
        "menu-move-project",
        s.tr("Move to project…"),
        with(State::choose_project),
    ));
    // Thread transfer (H9): to another machine holding the project.
    if !crate::machines::transfer::destinations(s, &id).is_empty() {
        entries.push(keys(
            "thread.move",
            Entry::item("menu-move", s.tr("Move to machine…"), with(State::ask_move)),
        ));
    }
    // Named swarms (H7): make it one, or add it to one of its project's, or release it.
    entries.extend(swarm_entries(s, &id, &thread.project));
    entries.push(Entry::Separator);
    entries.push(Entry::item("menu-delete", s.tr("Delete…"), with(State::ask_delete)).danger());
    entries
}

/// Copy can target a different thread from the one being read. Subscribe only
/// while its menu is open, without switching selection or marking it read.
pub(super) fn sync_copy_watch(s: &mut State) {
    let target = match &s.sidebar.menu {
        Some(super::MenuState {
            page: MenuPage::Copy,
            target: Target::Thread(id),
            ..
        }) if s.selected.as_ref() != Some(id) => Some(id),
        _ => None,
    };
    if s.sidebar.copy_watch.as_ref() == target {
        return;
    }
    if let Some(previous) = s.sidebar.copy_watch.take()
        && s.selected.as_ref() != Some(&previous)
    {
        if let Some(outbox) = &s.outbox {
            outbox.unwatch(previous.clone());
        }
        s.store.threads.remove(&previous);
    }
    if let (Some(id), Some(outbox)) = (target, &s.outbox) {
        outbox.watch(id.clone());
        s.sidebar.copy_watch = Some(id.clone());
    }
}

fn copy_menu(s: &State, th: &Theme, id: &ThreadId, at: &widgets::MenuAt) -> El {
    let mut menu = widgets::menu_panel(
        th,
        col().key(MENU_GLASS).w(256.).padding(6.).gap(1.),
        at,
        close,
        State::admit_menu,
    );
    let item = |key: &str, label: String| {
        motion::hover(
            row()
                .key(key.to_owned())
                .role("menuitem")
                .label(label.clone())
                .focusable(true)
                .hit()
                .w_full()
                .h(34.)
                .px(11.)
                .center_y()
                .radius(crate::theme::radius::EXCERPT)
                .child(text::clipped(th, label, text::SCRIPT_MENU).color(th.ink).shrink()),
            ftll_design::theme::brand::palette(th).input,
        )
    };
    for (key, label, value) in [
        (
            "menu-copy-link",
            localized!(th, "Thread link", "Enlace al hilo"),
            Some(crate::organize::thread_link(id)),
        ),
        ("menu-copy-id", th.tr("Thread ID").into(), Some(id.to_string())),
        (
            "menu-copy-branch",
            localized!(th, "Branch name", "Nombre de rama"),
            s.thread_branch(id),
        ),
        (
            "menu-copy-path",
            localized!(th, "Working folder", "Carpeta de trabajo"),
            s.thread_folder(id),
        ),
    ] {
        if let Some(value) = value {
            menu = menu.child(item(key, label).on_press_tx(move |s: &mut State, tx: &mut Tx| {
                tx.copy(value.clone());
                close(s);
            }));
        }
    }
    let loaded = s.store.threads.contains_key(id);
    let label = if loaded {
        localized!(th, "Last response", "Última respuesta")
    } else if s.store.unavailable.contains_key(id) {
        localized!(th, "Response unavailable", "Respuesta no disponible")
    } else {
        localized!(th, "Loading response…", "Cargando respuesta…")
    };
    let id = id.clone();
    let key = if loaded {
        "menu-copy-response"
    } else {
        "menu-copy-pending"
    };
    menu.child(
        item(key, label)
            .disabled(!loaded)
            .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                let response = s.store.threads.get(&id).and_then(|view| {
                    view.items.iter().rev().find_map(|item| match &item.body {
                        TurnItemBody::AssistantMessage { text, .. }
                            if item.parent.is_none() && !text.is_empty() =>
                        {
                            Some(text)
                        }
                        _ => None,
                    })
                });
                if let Some(response) = response {
                    tx.copy(response.clone());
                } else {
                    s.notice = Some(localized!(
                        s,
                        "This thread has no response to copy.",
                        "No hay respuestas para copiar en este hilo."
                    ));
                }
                close(s);
            }),
    )
}

fn project_entries(s: &State, id: &ftll_protocol::ProjectId) -> Vec<Entry<State>> {
    let Some(project) = s.store.shell.projects.iter().find(|p| &p.id == id) else {
        return Vec::new();
    };
    let (pin, archive, path) = (id.clone(), id.clone(), project.path.clone());
    let pinned = project.sidebar.pinned;
    let archived = project.sidebar.archived;
    // Hub core: start the project's swarm, or open the one it has. Only a commander has swarms.
    let swarm = s.store.fleet.is_some().then(|| {
        let project = id.clone();
        match s.hub_of(id).filter(|hub| hub.enabled) {
            // The registry's own actions, for this project.
            Some(_) => Entry::item(
                "menu-project-swarm",
                s.tr("Open this project's swarm"),
                move |s: &mut State, tx: &mut Tx| {
                    s.run_swarm_action(project.clone(), crate::hub::keys::OPEN, tx)
                },
            ),
            None => Entry::item(
                "menu-project-swarm",
                s.tr("Start a swarm for this project"),
                move |s: &mut State, tx: &mut Tx| {
                    s.run_swarm_action(project.clone(), crate::hub::keys::START, tx)
                },
            ),
        }
    });
    // Named swarms (H7): a new one in this project, and any archived to restore.
    let named = s.store.fleet.is_some().then(|| {
        let project = id.clone();
        Entry::item(
            "menu-project-named",
            s.tr("New swarm…"),
            move |s: &mut State, _: &mut Tx| s.new_named_swarm(project.clone()),
        )
    });
    let restore = crate::captains::archived(s, id)
        .into_iter()
        .map(|(captain, name)| {
            Entry::item(
                format!("menu-project-restore-{captain}"),
                localized!(s, "Restore {name}", "Restaurar {name}"),
                move |s: &mut State, _: &mut Tx| s.restore_captain(captain.clone()),
            )
        });
    let mut entries: Vec<Entry<State>> = swarm
        .into_iter()
        .chain(named)
        .chain(restore)
        .chain([Entry::Separator])
        .collect();
    if entries.len() == 1 {
        entries.clear();
    }
    if s.selected_project().as_ref() == Some(id) {
        let project = id.clone();
        entries.push(Entry::item(
            "menu-project-scripts",
            s.tr("Project scripts"),
            move |s: &mut State, _: &mut Tx| s.open_scripts_menu(Some(project.clone())),
        ));
    }
    entries.extend([
        Entry::item("menu-project-identity", s.tr("Edit name and icon…"), {
            let project = id.clone();
            move |s: &mut State, _: &mut Tx| s.edit_identity(project.clone())
        }),
        Entry::item(
            "menu-project-pin",
            if pinned {
                s.tr("Unpin project")
            } else {
                s.tr("Pin project")
            },
            move |s: &mut State, _: &mut Tx| s.pin_project(pin.clone(), !pinned),
        ),
        Entry::item("menu-project-import", s.tr("Import conversation…"), {
            let project = id.clone();
            move |s: &mut State, tx: &mut Tx| s.pick_conversation(project.clone(), tx)
        }),
        // New and publish (N1): the project's repository made on GitHub.
        Entry::item("menu-project-publish", s.tr("Publish to GitHub…"), {
            let project = id.clone();
            move |s: &mut State, _: &mut Tx| s.open_publish(project.clone())
        }),
        Entry::item(
            "menu-project-copy-path",
            s.tr("Copy path"),
            move |_: &mut State, tx: &mut Tx| {
                tx.copy(path.clone());
            },
        ),
        Entry::Separator,
        Entry::item(
            "menu-project-archive",
            if archived {
                s.tr("Unarchive project")
            } else {
                s.tr("Archive project")
            },
            move |s: &mut State, _: &mut Tx| s.archive_project(archive.clone(), !archived),
        ),
    ]);
    entries
}

// Named swarms (H7)
/// A thread's swarm entries: make it a swarm, or join or leave one of its project's.
fn swarm_entries(
    s: &State,
    id: &ftll_protocol::ThreadId,
    project: &ftll_protocol::ProjectId,
) -> Vec<Entry<State>> {
    if s.store.fleet.is_none() || s.captain_of_thread(id).is_some() || s.store.hubs.is_pm(id) {
        return Vec::new();
    }
    let mut entries = vec![Entry::item(
        "menu-make-swarm",
        s.tr("Make this thread a swarm…"),
        {
            let id = id.clone();
            move |s: &mut State, _: &mut Tx| s.promote_to_swarm(id.clone())
        },
    )];
    let member = s.captain_with(id).map(|c| c.id.clone());
    for captain in s
        .store
        .hubs
        .captains
        .iter()
        .filter(|c| !c.archived && &c.project == project)
    {
        let (captain_id, thread) = (captain.id.clone(), id.clone());
        let joined = member.as_ref() == Some(&captain.id);
        entries.push(Entry::item(
            format!("menu-swarm-{}", captain.id),
            &if joined {
                localized!(s, "Release from {}", "Quitar de {}", captain.name)
            } else {
                localized!(s, "Add to {}", "Añadir a {}", captain.name)
            },
            move |s: &mut State, _: &mut Tx| s.captain_thread(captain_id.clone(), thread.clone(), !joined),
        ));
    }
    entries
}

// Thread groups (N1)
/// A named group's menu: rename it, or ungroup its threads.
fn group_entries(s: &State, name: &str) -> Vec<Entry<State>> {
    let (rename, ungroup) = (name.to_owned(), name.to_owned());
    vec![
        Entry::item(
            "menu-group-rename",
            s.tr("Rename group…"),
            move |s: &mut State, _: &mut Tx| s.ask_rename_group(rename.clone()),
        ),
        Entry::item(
            "menu-group-ungroup",
            s.tr("Ungroup"),
            move |s: &mut State, _: &mut Tx| s.ungroup(&ungroup),
        ),
    ]
}

/// The open context menu, if any.
/// Which tool calls the transcript shows, the current one checked.
fn tools_entries(s: &State) -> Vec<Entry<State>> {
    use crate::thread::ToolVisibility;
    let current = s.transcript.timeline.mode();
    let mut entries = vec![Entry::Heading(s.tr("Tool calls").into())];
    for mode in ToolVisibility::ALL {
        let entry = Entry::item(
            format!("tools-{mode:?}"),
            s.tr(mode.label()),
            move |s: &mut State, _: &mut Tx| s.set_tool_visibility(mode),
        );
        entries.push(if mode == current { entry.hint("✓") } else { entry });
    }
    entries
}

/// Anchor a right-click like a button so a long menu can flip or scroll
/// without putting its last actions below the window.
pub(super) fn pointer_anchor(s: &State) -> Option<El> {
    match s.sidebar.menu.as_ref()? {
        super::MenuState {
            target: Target::Thread(_),
            at: widgets::MenuAt::Point(x, y),
            ..
        } => Some(rune::el().key("thread-menu-point").absolute(*x, *y).size(0., 0.)),
        _ => None,
    }
}

pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    let menu = s.sidebar.menu.as_ref()?;
    let th = glass::admitted(th, s.appearance.menu);
    let at = match (&menu.target, &menu.at) {
        (Target::Thread(_), widgets::MenuAt::Point(..)) => &widgets::MenuAt::Beside("thread-menu-point"),
        _ => &menu.at,
    };
    let entries = match &menu.target {
        Target::Thread(id) if menu.page == MenuPage::Copy => return Some(copy_menu(s, &th, id, at)),
        Target::Thread(id) => thread_entries(s, id, menu.page),
        Target::Project(id) => project_entries(s, id),
        Target::Tools => tools_entries(s),
        // Thread groups (N1)
        Target::Group(name) => group_entries(s, name),
    };
    if entries.is_empty() {
        return None;
    }
    if let Target::Thread(id) = &menu.target {
        let older = menu.page == MenuPage::Main && s.sidebar_thread(id)?.sidebar.can.predates_forks;
        return Some(widgets::thread_menu(
            &th,
            at,
            entries,
            older,
            window,
            close,
            State::admit_menu,
        ));
    }
    Some(widgets::menu(
        &th,
        MENU_GLASS,
        &menu.at,
        entries,
        close,
        State::admit_menu,
    ))
}

/// The delete question's layer: the question while one is asked, and its glass as it leaves.
pub fn confirm(s: &State, th: &Theme) -> Option<El> {
    let question = s.sidebar.confirm_delete.as_ref().map(|thread| {
        s.store
            .shell
            .thread(thread)
            .map_or_else(|| thread.to_string(), |t| t.title.clone())
    });
    // The layer covers the window, so it stays mounted only while it asks or while its glass is
    // still leaving with the blur.
    let leaving = s.appearance.blur.holder() == Some(CONFIRM_GLASS);
    if question.is_none() && !leaving {
        return None;
    }
    let title = question.map(|title| localized!(th, "Delete “{title}”?", "¿Eliminar «{title}»?"));
    let th = glass::admitted(th, s.appearance.confirm);
    Some(widgets::confirm(
        &th,
        "confirm-delete",
        CONFIRM_GLASS,
        title.as_deref().map(|title| Question {
            title,
            body: th.tr("The thread and its OpenCode session are deleted. This can't be undone."),
            yes: (th.tr("Delete"), State::confirm_delete),
            no: State::cancel_delete,
        }),
        State::admit_confirm,
    ))
}
