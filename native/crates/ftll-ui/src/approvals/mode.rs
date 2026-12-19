//! The runtime mode picker: a button in the composer's toolbar and the menu above it.

use crate::i18n::Translate;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{PermissionGrant, ProjectTrust, RuntimeMode};
use rune::{Align, El, Side, col, row};

use super::mode_label;
use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Theme, glass, icon, motion, parts, radius, size, space, text};

const MENU_WIDTH: f32 = 440.0;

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

fn description(th: &Theme, mode: RuntimeMode) -> String {
    match mode {
        RuntimeMode::ApprovalRequired => localized!(
            th,
            "Approve each command and edit",
            "Aprueba cada comando y edición"
        ),
        RuntimeMode::AutoAcceptEdits => localized!(
            th,
            "Ask before running commands",
            "Pregunta antes de ejecutar comandos"
        ),
        RuntimeMode::Auto => localized!(
            th,
            "OpenCode asks before each change",
            "OpenCode pregunta antes de cada cambio"
        ),
        RuntimeMode::FullAccess => localized!(
            th,
            "Only ask before publishing an artifact",
            "Pregunta solo antes de publicar un artefacto"
        ),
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
        motion::hover(
            row()
                .role("button")
                .hit()
                .center_y()
                .gap(6.)
                .shrink()
                .min_w(0.)
                .px(space::X2)
                .h(size::PILL)
                .child(icon::small(&icon::SHIELD, th.ink2))
                .child(
                    text::clipped(th, name, brand::geist(13., 450., 21.))
                        .color(th.ink)
                        .shrink(),
                )
                .child(icon::small(&icon::CHEVRON_DOWN, th.ink3)),
            th.hover,
        )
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
    let p = palette(th);
    let mut menu = glass::submenu(
        th,
        col()
            .key("runtime-mode-menu")
            .motion(motion::GLIDE)
            .role("menu")
            .w(MENU_WIDTH)
            .padding(6.)
            .max_h(560.)
            .scroll(rune::ScrollSpec { stick_bottom: false })
            .anchored("runtime-mode", Side::Top, Align::Start, space::X1)
            .modal(true, |s: &mut State| s.approvals.picker_open = false),
    )
    .child(
        text::line(
            th,
            localized!(th, "Permission mode", "Modo de permisos"),
            brand::geist(12., 540., 18.),
        )
        .color(p.muted_foreground)
        .px(10.)
        .pt(12.)
        .pb(6.),
    );
    for (index, mode) in RuntimeMode::ALL.into_iter().enumerate() {
        let chosen = mode == current;
        let name = th.tr(mode_label(mode));
        let detail = description(th, mode);
        let item = row()
            .key(format!("mode-{}", slug(mode)))
            .role("menuitemradio")
            .checked(chosen)
            .press_fill(th.select)
            .label(name)
            .focusable(true)
            .hit()
            .w_full()
            .px(12.)
            .py(10.)
            .gap(12.)
            .center_y()
            .radius(radius::CONTROL)
            .child(
                col()
                    .grow(1.)
                    .shrink()
                    .w(0.)
                    .gap(1.)
                    .child(text::line(th, name, brand::geist(15., 480., 23.)).color(p.foreground))
                    .child(text::para(th, detail, text::NEW_THREAD_META).color(p.muted_foreground)),
            )
            .children(chosen.then(|| icon::small(&icon::CHECK, p.foreground)))
            .child(text::line(th, (index + 1).to_string(), text::NEW_THREAD_TIME).color(p.muted_foreground))
            .on_press(move |s: &mut State| s.set_runtime_mode(mode));
        menu = menu.child(if chosen {
            item.fill(p.input)
        } else {
            motion::hover(item, p.accent)
        });
    }
    let grants = s
        .thread()
        .map(|view| view.thread.grants.as_slice())
        .unwrap_or_default();
    if !grants.is_empty() {
        let count = grants.len();
        let rules = if count == 1 {
            localized!(th, "1 rule", "1 regla")
        } else {
            localized!(th, "{count} rules", "{count} reglas")
        };
        let label = if s.approvals.managing_grants {
            th.tr("Done").to_owned()
        } else {
            localized!(th, "Manage", "Gestionar")
        };
        menu = menu
            .child(
                row()
                    .w_full()
                    .min_h(70.)
                    .center_y()
                    .px(12.)
                    .gap(13.)
                    .border_sides(glass::TOP, p.border)
                    .child(
                        col()
                            .grow(1.)
                            .gap(3.)
                            .child(
                                text::line(
                                    th,
                                    localized!(th, "Saved permissions", "Permisos guardados"),
                                    brand::geist(15., 500., 23.),
                                )
                                .color(p.foreground),
                            )
                            .child(text::line(th, rules, text::NEW_THREAD_META).color(p.muted_foreground)),
                    )
                    .child(
                        theme::button(th, "manage-grants", &label, Tone::Secondary)
                            .expanded(s.approvals.managing_grants)
                            .on_press(|s: &mut State| {
                                s.approvals.managing_grants = !s.approvals.managing_grants
                            }),
                    ),
            )
            .children(s.approvals.managing_grants.then(|| granted(grants, th)));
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
                localized!(
                    th,
                    "Default · {}",
                    "Predeterminado · {}",
                    th.tr(mode_label(default))
                ),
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
