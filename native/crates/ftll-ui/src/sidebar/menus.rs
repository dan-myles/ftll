//! Context menus for a thread and a project, and the delete confirmation.

use crate::i18n::Translate;
use ftll_protocol::{Shelf, ThreadStatus};
use rune::{El, Tx};

use super::{MenuPage, Target};
use crate::app::State;
use crate::appearance::{CONFIRM_GLASS, MENU_GLASS};
use crate::theme::{Theme, glass};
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
    // Organize (N1): what the thread's Copy page copies.
    if page == MenuPage::Copy {
        return copy_entries(s, &id);
    }

    let shelf = thread.sidebar.shelf;
    // Palette, keys and notifications: each hint is the keys its action has now.
    let keys = |id: &str, entry: Entry<State>| match s.keys.label(id) {
        Some(label) => entry.hint(&label),
        None => entry,
    };
    let mut entries = vec![
        keys(
            "thread.pin",
            Entry::item(
                "menu-pin",
                if shelf == Shelf::Pinned {
                    localized!(s, "Unpin thread", "Desfijar hilo")
                } else {
                    localized!(s, "Pin thread", "Fijar hilo")
                },
                with(State::toggle_pin),
            ),
        ),
        keys(
            "thread.rename",
            Entry::item(
                "menu-rename",
                localized!(s, "Rename…", "Cambiar nombre…"),
                with(State::start_rename),
            ),
        ),
    ];
    // Thread groups (N1): join one (or move to another), or leave it.
    entries.push(Entry::item(
        "menu-group",
        if thread.group.is_some() {
            s.tr("Move to group…")
        } else {
            s.tr("Add to group…")
        },
        with(State::ask_group),
    ));
    if thread.group.is_some() {
        entries.push(Entry::item(
            "menu-group-leave",
            s.tr("Remove from group"),
            with(State::leave_group),
        ));
    }
    entries.push(match shelf {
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
    });
    // Copy has its own page so the common actions stay near the pointer.
    entries.push(
        Entry::item("menu-copy", s.tr("Copy"), |s: &mut State, _: &mut Tx| {
            if let Some(menu) = &mut s.sidebar.menu {
                menu.page = MenuPage::Copy;
            }
        })
        .hint("›")
        .keep_open(),
    );
    entries.push(Entry::Separator);
    // Thread windows (N1)
    entries.push(Entry::item(
        "menu-popout",
        s.tr("Open in new window"),
        with(State::pop_out),
    ));
    if thread.sidebar.can.predates_forks {
        entries.push(Entry::Disabled {
            key: "menu-fork-unavailable".into(),
            label: localized!(s, "Fork unavailable", "Bifurcación no disponible"),
            why: s.tr(crate::sidebar::PREDATES_FORKS).into(),
        });
    } else if thread.sidebar.can.fork {
        entries.push(Entry::item("menu-fork", s.tr("Fork from here"), {
            let id = id.clone();
            move |s: &mut State, _: &mut Tx| s.fork_thread(id.clone(), None)
        }));
    }
    entries.push(Entry::Separator);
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
    entries.push(if shelf == Shelf::Archived {
        Entry::item("menu-unarchive", s.tr("Restore"), with(State::ask_restore))
    } else {
        keys(
            "thread.archive",
            Entry::item("menu-archive", s.tr("Archive thread"), with(State::ask_archive)),
        )
    });
    entries.push(Entry::item("menu-delete", s.tr("Delete…"), with(State::ask_delete)).danger());
    entries
}

// Organize (N1)
/// Read the response at press time. A streaming update never scans the transcript.
fn copy_entries(s: &State, id: &ftll_protocol::ThreadId) -> Vec<Entry<State>> {
    let keys = |action: &str, entry: Entry<State>| match s.keys.label(action) {
        Some(label) => entry.hint(&label),
        None => entry,
    };
    let copy = |key: &str, label: &str, value: String| {
        Entry::item(key, label, move |_: &mut State, tx: &mut Tx| {
            tx.copy(value.clone())
        })
    };
    let mut entries = vec![
        keys(
            "thread.copyLink",
            copy(
                "menu-copy-link",
                &localized!(s, "Thread link", "Enlace del hilo"),
                crate::organize::thread_link(id),
            ),
        ),
        keys(
            "thread.copyId",
            copy("menu-copy-id", s.tr("Thread ID"), id.to_string()),
        ),
    ];
    if let Some(branch) = s.thread_branch(id) {
        entries.push(keys(
            "thread.copyBranch",
            copy(
                "menu-copy-branch",
                &localized!(s, "Branch name", "Nombre de la rama"),
                branch,
            ),
        ));
    }
    if let Some(folder) = s.thread_folder(id) {
        entries.push(copy(
            "menu-copy-path",
            &localized!(s, "Working folder", "Carpeta de trabajo"),
            folder,
        ));
    }
    let label = localized!(s, "Last response", "Última respuesta");
    if (s.selected.as_ref() == Some(id) || s.sidebar.copy_watch.as_ref() == Some(id))
        && s.store.threads.contains_key(id)
    {
        let id = id.clone();
        entries.push(Entry::item(
            "menu-copy-response",
            label,
            move |s: &mut State, tx: &mut Tx| {
                let response = s.store.threads.get(&id).and_then(|thread| {
                    thread.items.iter().rev().find_map(|item| match &item.body {
                        ftll_protocol::TurnItemBody::AssistantMessage {
                            text,
                            streaming: false,
                        } if item.parent.is_none()
                            && item.status == ftll_protocol::ItemStatus::Completed
                            && !text.trim().is_empty() =>
                        {
                            Some(text)
                        }
                        _ => None,
                    })
                });
                if let Some(text) = response {
                    tx.copy(text.clone());
                } else {
                    s.notice = Some(localized!(
                        s,
                        "This thread has no completed response yet.",
                        "Este hilo aún no tiene una respuesta completa."
                    ));
                }
            },
        ));
    } else {
        entries.push(Entry::Disabled {
            key: "menu-copy-response-wait".into(),
            label,
            why: if s.store.unavailable.contains_key(id) || s.outbox.is_none() {
                localized!(s, "Couldn’t load this thread.", "No se pudo cargar este hilo.")
            } else {
                localized!(s, "Loading this thread…", "Cargando este hilo…")
            },
        });
    }
    entries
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

pub fn view(s: &State, th: &Theme) -> Option<El> {
    let menu = s.sidebar.menu.as_ref()?;
    let entries = match &menu.target {
        Target::Thread(id) => thread_entries(s, id, menu.page),
        Target::Project(id) => project_entries(s, id),
        Target::Tools => tools_entries(s),
        // Thread groups (N1)
        Target::Group(name) => group_entries(s, name),
    };
    if entries.is_empty() {
        return None;
    }
    let th = glass::admitted(th, s.appearance.menu);
    Some(widgets::sidebar_menu(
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

/// Borrow a subscription for the Copy page. Switching to that thread hands the
/// subscription to the transcript, which will release it on the next selection.
pub(super) fn watch_copy(s: &mut State) -> bool {
    let target = match &s.sidebar.menu {
        Some(super::MenuState {
            target: Target::Thread(id),
            page: MenuPage::Copy,
            ..
        }) if s.selected.as_ref() != Some(id) => Some(id),
        _ => None,
    };
    if target == s.sidebar.copy_watch.as_ref() || (s.outbox.is_none() && s.sidebar.copy_watch.is_none()) {
        return false;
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
        s.store.threads.remove(id);
        s.store.unavailable.remove(id);
        outbox.watch(id.clone());
        s.sidebar.copy_watch = Some(id.clone());
    }
    true
}
