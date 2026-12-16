//! The runtime mode picker: a button in the composer's toolbar and the menu above it.

use crate::i18n::Translate;
use ftll_protocol::{PermissionGrant, ProjectTrust, RuntimeMode};
use rune::{Align, El, Side, col, row};

use super::mode_label;
use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, glass, icon, motion, parts, size, space, text};

const MENU_WIDTH: f32 = 340.0;

/// The picker's shortcut, as this platform writes it.
const PICKER_KEYS: &str = if cfg!(target_os = "macos") {
    "⌘⇧A"
} else {
    "Ctrl+Shift+A"
};

fn slug(mode: RuntimeMode) -> &'static str {
    match mode {
        RuntimeMode::ApprovalRequired => "approval-required",
        RuntimeMode::AutoAcceptEdits => "auto-accept-edits",
        RuntimeMode::Auto => "auto",
        RuntimeMode::FullAccess => "full-access",
    }
}

fn detail(mode: RuntimeMode) -> &'static str {
    match mode {
        RuntimeMode::ApprovalRequired => "Asks before commands and file edits.",
        RuntimeMode::AutoAcceptEdits => "Edits files without asking; asks before commands.",
        RuntimeMode::Auto => "OpenCode has no automatic review, so this asks like Approval required.",
        RuntimeMode::FullAccess => {
            "Runs commands and edits files without asking. Publishing an artifact still asks, as OpenCode never lets a blanket grant cover it."
        }
    }
}

/// No hue for a mode: amber is for what waits on the user, blue for what runs. Full access
/// alone is marked, as the one that never asks.
fn mark(mode: RuntimeMode) -> Status {
    match mode {
        RuntimeMode::FullAccess => Status::Failed,
        _ => Status::Idle,
    }
}

/// Compact permissions keep the same menu and announce the current mode.
pub fn picker(s: &State, th: &Theme, compact: bool) -> El {
    let mode = s.runtime_mode();
    let name = th.tr(mode_label(mode));
    let label = localized!(th, "Permissions: {name}", "Permisos: {name}");
    let trigger = if compact {
        parts::icon_button_at(th, &icon::SHIELD, &label, size::PILL).children(
            (mode == RuntimeMode::FullAccess).then(|| {
                motion::screen(
                    rune::el()
                        .key("mode-warning")
                        .absolute(size::PILL - 6., 2.)
                        .size(5., 5.)
                        .fill(th.fail),
                )
            }),
        )
    } else {
        parts::picker(th, name)
    };
    // The menu casts a shadow across this key. Keep its face steady
    // when the shadow lifts so the words don't brighten twice.
    let trigger = if s.approvals.picker_open {
        trigger.border(1., th.line_strong)
    } else {
        trigger
    };
    trigger
        .press_fill(th.select)
        .key("runtime-mode")
        .help(format!("{label} · {PICKER_KEYS}"))
        .label(label)
        .focusable(true)
        .on_press(|s: &mut State| s.toggle_mode_picker())
}

/// The picker's menu while it is open, anchored to [`picker`]'s trigger: its own element, so a
/// toolbar that clips its chips doesn't clip the menu.
pub fn picker_menu(s: &State, th: &Theme) -> Option<El> {
    s.approvals.picker_open.then(|| menu(s, th, s.runtime_mode()))
}

fn menu(s: &State, th: &Theme, current: RuntimeMode) -> El {
    let mut menu = glass::submenu(
        th,
        col()
            .key("runtime-mode-menu")
            .motion(motion::GLIDE)
            .role("menu")
            .w(MENU_WIDTH)
            .py(space::X1)
            .anchored("runtime-mode", Side::Top, Align::Start, space::X1)
            .modal(true, |s: &mut State| s.approvals.picker_open = false),
    );
    for (index, mode) in RuntimeMode::ALL.into_iter().enumerate() {
        let chosen = mode == current;
        let item = col()
            .key(format!("mode-{}", slug(mode)))
            .role("menuitemradio")
            .checked(chosen)
            .press_fill(th.select)
            .label(th.tr(mode_label(mode)))
            .focusable(true)
            .w_full()
            .px(space::X3)
            .py(space::X2)
            .gap(2.0)
            .child(
                row()
                    .w_full()
                    .gap(space::X2)
                    .center_y()
                    .child(parts::mark(th, mark(mode)))
                    .child(text::line(th, th.tr(mode_label(mode)), text::UI).color(th.ink))
                    .children(chosen.then(|| text::line(th, "✓", text::UI).color(th.ink)))
                    .child(row().grow(1.0))
                    .child(text::line(th, (index + 1).to_string(), text::FIGURE).color(th.ink3)),
            )
            .child(text::para(th, th.tr(detail(mode)), text::UI).color(th.ink3))
            .on_press(move |s: &mut State| s.set_runtime_mode(mode));
        menu = menu.child(if chosen {
            glass::lit(th, item)
        } else {
            motion::hover(item, th.hover)
        });
    }
    let grants = s
        .thread()
        .map(|view| view.thread.grants.as_slice())
        .unwrap_or_default();
    if !grants.is_empty() {
        menu = menu.child(granted(grants, th));
    }
    menu = menu.children(folder_config(s, th));
    let default = s.store.shell.default_runtime_mode;
    let footer = row()
        .w_full()
        .px(space::X3)
        .pt(space::X2)
        .pb(space::X1)
        .gap(space::X2)
        .center_y()
        .border_sides(glass::TOP, th.line)
        .child(
            text::line(
                th,
                localized!(th, "New: {}", "Nuevo: {}", th.tr(mode_label(default))),
                text::UI,
            )
            .key("default-mode")
            .color(th.ink3),
        )
        .child(row().grow(1.0))
        .children((default != current).then(|| {
            theme::button(th, "use-as-default", th.tr("Make default"), Tone::Secondary)
                .label(localized!(
                    th,
                    "Use {} for new threads",
                    "Usar {} para hilos nuevos",
                    th.tr(mode_label(current))
                ))
                .on_press(move |s: &mut State| s.set_default_runtime_mode(current))
        }));
    crate::widgets::above_composer(th, menu.child(footer))
}

/// What "Always allow" added to this thread, each with a way to take it back.
fn granted(grants: &[PermissionGrant], th: &Theme) -> El {
    let mut list = col()
        .key("grants")
        .w_full()
        .px(space::X3)
        .pt(space::X2)
        .pb(space::X1)
        .gap(space::X1)
        .border_sides(glass::TOP, th.line)
        .child(text::line(th, th.tr("Always allowed in this thread"), text::UI).color(th.ink3));
    for (index, grant) in grants.iter().enumerate() {
        let revoked = grant.clone();
        list = list.child(
            row()
                .key(format!("grant-{index}"))
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(text::line(th, action_label(th, &grant.action), text::UI).color(th.ink3))
                .child(
                    text::para(th, grant.pattern.clone(), text::CODE)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    theme::button(
                        th,
                        &format!("grant-{index}-revoke"),
                        th.tr("Remove"),
                        Tone::Secondary,
                    )
                    .label(localized!(
                        th,
                        "Stop allowing {} {}",
                        "Dejar de permitir {} {}",
                        grant.action,
                        grant.pattern
                    ))
                    .on_press(move |s: &mut State| s.revoke_grant(revoked.clone())),
                ),
        );
    }
    list
}

fn action_label<'a>(th: &Theme, action: &'a str) -> &'a str {
    match action {
        "shell" | "bash" => th.tr("Command"),
        "edit" => th.tr("Edit"),
        "read" => th.tr("Read"),
        "external_directory" => th.tr("Outside folder"),
        "webfetch" => th.tr("Fetch"),
        other => other,
    }
}

/// The folder's choice about its own OpenCode config, once the user made one, and a way to change
/// it for new threads.
fn folder_config(s: &State, th: &Theme) -> Option<El> {
    let project = s.selected_project()?;
    let trust = s
        .store
        .shell
        .projects
        .iter()
        .find(|known| known.id == project)?
        .trust;
    let (state, change, to) = match trust {
        ProjectTrust::Undecided => return None,
        ProjectTrust::Trusted => (
            th.tr("This folder's OpenCode config runs."),
            th.tr("Run new threads without it"),
            ProjectTrust::WithoutProjectConfig,
        ),
        ProjectTrust::WithoutProjectConfig => (
            th.tr("This folder's OpenCode config is off."),
            th.tr("Trust it for new threads"),
            ProjectTrust::Trusted,
        ),
    };
    Some(
        row()
            .key("folder-config")
            .w_full()
            .px(space::X3)
            .pt(space::X2)
            .pb(space::X1)
            .gap(space::X2)
            .center_y()
            .border_sides(glass::TOP, th.line)
            .child(text::para(th, state, text::UI).color(th.ink3).grow(1.0).shrink())
            .child(
                theme::button(th, "folder-config-change", change, Tone::Secondary)
                    .on_press(move |s: &mut State| s.set_project_trust(to)),
            ),
    )
}
