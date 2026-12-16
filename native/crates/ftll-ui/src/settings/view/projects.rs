//! Keep an override's controls beside the project or machine they change.

use ftll_design::theme::brand;
use ftll_protocol::git::WorkspaceChoice;
use ftll_protocol::settings::{self, Def, Level, Page};
use rune::{El, col, row};
use serde_json::Value;

use super::preferences::{choice, options, preference, preference_row, section};
use super::{control, current, github_budget, picker, place_name, source, unit_for};
use crate::app::State;
use crate::i18n::Translate;
use crate::settings::{self as prefs, repositories};
use crate::theme::{self, Theme, glass, icon, motion, parts::Tone, text};

const PREFIX: &str = "git.branch_prefix";
const CLEANUP: &str = "worktrees.cleanup_archived_days";

fn origin(s: &State, th: &Theme, def: &'static Def) -> Option<El> {
    let level = &s.settings.context;
    (*level != Level::Global
        || prefs::saving(s, def.key, level)
        || prefs::resolved(s, def.key).is_none_or(|r| r.from.is_some()))
    .then(|| source(s, th, def))
}

fn branches(s: &State, th: &Theme) -> El {
    let prefix = settings::def(PREFIX).expect("branch prefix");
    let pull = settings::def("git.auto_pull").expect("automatic pull");
    let value = current(s, prefix);
    let example = s
        .settings
        .fields
        .get(PREFIX)
        .map_or_else(|| value.as_str().unwrap_or_default(), |edit| edit.text.trim());
    let detail = localized!(
        th,
        "Example branch {example}diff-view",
        "Rama de ejemplo {example}diff-view"
    );
    let field = col()
        .w_full()
        .gap(8.)
        .key("setting-git.branch_prefix")
        .child(text::line(th, th.tr(prefix.title), brand::geist(14., 500., 21.)).color(th.ink))
        .child(control(s, th, prefix).0)
        .child(
            text::para(th, detail, brand::geist(13., 400., 20.))
                .color(th.ink2)
                .wrap_anywhere(),
        )
        .children(origin(s, th, prefix));
    let toggle = preference(
        th,
        th.tr(pull.title),
        &localized!(
            th,
            "Fast-forward clean branches before creating a worktree.",
            "Avanza las ramas sin cambios antes de crear un árbol de trabajo."
        ),
        control(s, th, pull).0,
    )
    .key("setting-git.auto_pull");
    col()
        .w_full()
        .gap(23.)
        .child(field)
        .child(col().w_full().child(toggle).children(origin(s, th, pull)))
}

fn cleanup(s: &State, th: &Theme) -> El {
    let def = settings::def(CLEANUP).expect("cleanup period");
    let days = current(s, def).as_i64().unwrap_or_default();
    let label = if days == 0 {
        th.tr("Never").to_owned()
    } else {
        format!("{days} {}", th.tr(unit_for("days", days)))
    };
    let action = picker(th, "choose-worktrees.cleanup_archived_days", &label)
        .on_press(|s: &mut State| s.settings.toggle_preference(CLEANUP));
    col()
        .w_full()
        .key(format!("setting-{CLEANUP}"))
        .child(preference(
            th,
            &localized!(
                th,
                "Remove archived worktrees",
                "Eliminar árboles de trabajo archivados"
            ),
            &localized!(
                th,
                "Keep branches and any worktree with local changes.",
                "Conserva las ramas y los árboles con cambios locales."
            ),
            action,
        ))
        .children((s.settings.preference == Some(CLEANUP)).then(|| options(control(s, th, def).0)))
        .children(origin(s, th, def))
}

fn summary(s: &State, th: &Theme, level: &Level) -> (&'static rune::Icon, String) {
    let glyph = if matches!(level, Level::Machine { .. }) {
        &icon::LAPTOP
    } else {
        &icon::GIT_BRANCH
    };
    let Some(values) = &s.settings.commander else {
        return (glyph, th.tr("Waiting for the construct").to_owned());
    };
    if s.settings.page == Page::SourceControl {
        let detail = if let Some(prefix) = values.get(PREFIX, level).and_then(Value::as_str) {
            localized!(th, "Uses {prefix}", "Usa {prefix}")
        } else if matches!(level, Level::Project { .. })
            && values
                .entries
                .iter()
                .any(|e| e.key == PREFIX && matches!(e.level, Level::Machine { .. }))
        {
            localized!(
                th,
                "Inherits the machine’s prefix",
                "Hereda el prefijo del equipo"
            )
        } else {
            let inherited = values.resolve(PREFIX, None, None).value;
            let prefix = inherited.as_str().unwrap_or_default();
            localized!(th, "Inherits {prefix}", "Hereda {prefix}")
        };
        return (glyph, detail);
    }
    match level {
        Level::Project { project } => {
            let count = values
                .get(settings::REPOSITORIES, level)
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            if count > 0 {
                (
                    glyph,
                    localized!(
                        th,
                        "{count} repositories · Separate worktrees",
                        "{count} repositorios · Árboles de trabajo separados"
                    ),
                )
            } else if matches!(s.new_thread_workspace(project), WorkspaceChoice::Local) {
                (
                    &icon::FOLDER,
                    localized!(th, "Use the project folder", "Usar la carpeta del proyecto"),
                )
            } else {
                (glyph, localized!(th, "New worktree", "Nuevo árbol de trabajo"))
            }
        }
        Level::Machine { machine } => {
            let days = values
                .resolve(CLEANUP, Some(machine), None)
                .value
                .as_i64()
                .unwrap_or_default();
            let detail = match days {
                0 => localized!(th, "Keep archived worktrees", "Conservar árboles archivados"),
                1 => localized!(th, "Remove after 1 day", "Eliminar tras 1 día"),
                _ => localized!(th, "Remove after {days} days", "Eliminar tras {days} días"),
            };
            (glyph, detail)
        }
        Level::Global => unreachable!("only overrides have rows"),
    }
}

fn override_row(s: &State, th: &Theme, key: String, title: &str, level: Level) -> El {
    let open = s.settings.context == level;
    let (glyph, detail) = summary(s, th, &level);
    let label = if open { th.tr("Done") } else { th.tr("Edit") };
    let edit_key = format!("edit-{key}");
    let action = theme::button(th, &key, label, Tone::Secondary)
        .label(format!("{label} {title}"))
        .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| {
            s.settings.preference = None;
            s.settings_context(if open { Level::Global } else { level.clone() });
            if !open {
                tx.scroll_into_view(edit_key.clone());
            }
        });
    let item = preference_row(th, title, &detail, action, Some(icon::icon(glyph, th.ink2)));
    col()
        .w_full()
        .key(format!("scope-{key}"))
        .child(item)
        .children(open.then(|| {
            let mut editor = col().w_full().gap(8.).pb(10.);
            if s.settings.page == Page::Worktrees {
                if matches!(s.settings.context, Level::Project { .. }) {
                    editor = editor.child(repositories::view(
                        s,
                        th,
                        settings::def(settings::REPOSITORIES).expect("layout"),
                    ));
                }
                editor = editor.child(cleanup(s, th));
            } else {
                editor = editor.child(branches(s, th));
            }
            motion::unfold(editor.key(format!("edit-{key}")))
        }))
}

fn overrides(s: &State, th: &Theme) -> El {
    let mut groups = col().w_full().gap(23.);
    if !s.store.shell.projects.is_empty() {
        let projects = s.store.shell.projects.iter().map(|project| {
            override_row(
                s,
                th,
                format!("context-project-{}", project.id),
                &project.name,
                Level::Project {
                    project: project.id.clone(),
                },
            )
        });
        let title = if s.settings.page == Page::Worktrees {
            th.tr("Project layout").to_owned()
        } else {
            localized!(th, "Project overrides", "Ajustes por proyecto")
        };
        let list = section(th, &title, projects);
        groups = groups.child(if s.settings.page == Page::Worktrees {
            list.key(format!("setting-{}", settings::REPOSITORIES))
        } else {
            list
        });
    }
    if let Some(fleet) = crate::machines::fleet(s)
        && !fleet.machines.is_empty()
    {
        let machines = fleet.machines.iter().map(|m| {
            override_row(
                s,
                th,
                format!("context-machine-{}", m.machine.id),
                m.machine.display_name(),
                Level::Machine {
                    machine: m.machine.id.clone(),
                },
            )
        });
        groups = groups.child(section(
            th,
            &localized!(th, "Machine overrides", "Ajustes por equipo"),
            machines,
        ));
    }
    groups
}

fn everywhere(s: &State, th: &Theme) -> El {
    let here = place_name(s, &s.settings.context);
    preference(
        th,
        th.tr("Everywhere"),
        &localized!(
            th,
            "Editing overrides for {here}.",
            "Editando ajustes para {here}."
        ),
        theme::button(th, "context-everywhere", th.tr("Edit"), Tone::Secondary).on_press(|s: &mut State| {
            s.settings.preference = None;
            s.settings_context(Level::Global);
        }),
    )
}

pub(super) fn source_control(s: &State, th: &Theme) -> Vec<El> {
    let mut out = vec![
        if s.settings.context == Level::Global {
            branches(s, th)
        } else {
            everywhere(s, th)
        },
        overrides(s, th),
    ];
    if let Some(budget) = &s.settings.github_budget {
        out.push(github_budget(s, th, budget));
    }
    out
}

pub(super) fn worktrees(s: &State, th: &Theme) -> Vec<El> {
    let layout = settings::def("worktrees.new_threads").expect("workspace");
    let grouped = s.settings.repositories.is_some()
        || prefs::resolved(s, settings::REPOSITORIES)
            .is_some_and(|r| r.value.as_array().is_some_and(|rows| !rows.is_empty()));
    let mut defaults = col().w_full();
    if !grouped {
        defaults = defaults.child(choice(
            s,
            th,
            layout,
            &localized!(
                th,
                "Existing threads keep their folders.",
                "Los hilos existentes conservan sus carpetas."
            ),
        ));
        if current(s, layout) != layout.default_value() {
            let reset = theme::button(th, "reset-worktrees.new_threads", th.tr("Reset"), Tone::Quiet)
                .on_press(|s: &mut State| s.reset_setting("worktrees.new_threads"));
            defaults = defaults.child(row().w_full().justify_end().child(reset));
        }
    }
    defaults = defaults.child(if s.settings.context == Level::Global {
        cleanup(s, th)
    } else {
        everywhere(s, th)
    });
    vec![defaults, overrides(s, th)]
}

// Paper's example edit. Keep the preview independent of the user's checkout.
const EXAMPLE: &str = "@@ -121,8 +121,9 @@
 // Restore both panes together
 fn restore_anchor(view: &mut Diff) {
     let line = view.cursor.line()
     let top = view.first_visible()

-    view.left.scroll_to(top)
+    let anchor = top.min(line)
+    view.scroll_to(anchor)
     view.refresh()
 }
";

fn preview(th: &Theme, split: bool) -> El {
    use crate::thread::diff::{self, LineKind};
    let lines = diff::lines(EXAMPLE);
    let count = |kind| lines.iter().filter(|l| l.kind == kind).count() as u32;
    let head = row()
        .w_full()
        .px(14.)
        .py(12.)
        .gap(12.)
        .center_y()
        .border_sides(glass::BOTTOM, th.line)
        .child(icon::icon(&icon::FILE_DIFF, th.ink2))
        .child(
            text::line(th, "git/panel.rs", brand::mono(13., 400., 20.))
                .color(th.ink)
                .grow(1.),
        )
        .child(diff::counts(th, count(LineKind::Added), count(LineKind::Removed)));
    let pane = |old: bool| {
        let mut body = col().grow(1.).w(0.).min_w(375. * th.text_scale);
        let mut removed = 0;
        for (i, line) in lines.iter().skip(1).enumerate() {
            let number = if !split {
                121 + i as u32
            } else if old {
                if let Some(n) = line.old {
                    removed += usize::from(line.kind == LineKind::Removed);
                    n
                } else {
                    if removed == 0 {
                        body = body.child(row().h(25. * th.text_scale));
                    }
                    removed = removed.saturating_sub(1);
                    continue;
                }
            } else if let Some(n) = line.new {
                n
            } else {
                continue;
            };
            let mut item = row()
                .w_full()
                .center_y()
                .min_h(25. * th.text_scale)
                .px(10.)
                .gap(16.);
            let (ink, code) = match line.kind {
                LineKind::Added => {
                    item = item.fill(th.add_bg);
                    (th.live, format!("+{}", line.text))
                }
                LineKind::Removed => {
                    item = item.fill(th.del_bg);
                    (th.fail, format!("−{}", line.text))
                }
                _ if line.text.starts_with("//") => (th.ink2, line.text.to_owned()),
                _ if line.text.starts_with("fn ") => (brand::palette(th).chart_3, line.text.to_owned()),
                _ => (th.ink, line.text.to_owned()),
            };
            body =
                body.child(
                    item.child(row().w(30. * th.text_scale).justify_end().child(
                        text::line(th, number.to_string(), brand::mono(12., 400., 18.)).color(th.ink2),
                    ))
                    .child(text::line(th, code, brand::mono(13., 400., 23.)).color(ink)),
                );
        }
        body
    };
    let sample = if split {
        row()
            .key("diff-preview-split")
            .w_full()
            .child(pane(true).border_sides(glass::RIGHT, th.line))
            .child(pane(false))
    } else {
        row().key("diff-preview-unified").w_full().child(pane(false))
    };
    col()
        .w_full()
        .radius(brand::RADIUS_FIELD)
        .border(1., th.line)
        .child(head)
        .child(col().w_full().scroll_x().child(motion::screen(sample)))
}

pub(super) fn diffs(s: &State, th: &Theme) -> Vec<El> {
    let def = settings::def("diffs.layout").expect("diff layout");
    let layout = preference(
        th,
        th.tr(def.title),
        &localized!(
            th,
            "Switch layouts at any time in the Diff panel.",
            "Cambia la vista en cualquier momento en el panel de diferencias."
        ),
        control(s, th, def).0,
    )
    .key("setting-diffs.layout");
    vec![
        layout,
        section(th, th.tr("Preview"), [preview(th, s.git.split())]),
    ]
}
