//! How git actions draw: the bar's control (the pull request's number, the quick action and the
//! menu button), the actions menu, the message sheet, the Pull request tab, Work on a pull
//! request, and the line saying how an action went. Every value comes from the design tokens.

use crate::i18n::Translate;
use crate::theme::font;
use ftll_design::theme::brand;
use ftll_protocol::git::{Forge, GitAction, PrChecks, PrReview, PrState};
use rune::{El, Tx, col, el, row, text_input};

use super::actions::{self, Facts};
use super::{Tab, inspector};
use crate::app::State;
use crate::theme::glass::{self, Admission, BlurSlot};
use crate::theme::parts::{self, Keys, Look, Tone};
use crate::theme::{self, Status, Theme, icon, motion, radius, size, space, text};
use crate::widgets::{Entry, MenuAt, menu};

pub const MENU_GLASS: &str = "git-actions-menu-glass";
pub const SHEET_GLASS: &str = "git-sheet-glass";
pub const WORK_GLASS: &str = "work-on-pr-glass";
pub const SAID_GLASS: &str = "git-said-glass";

/// The sheet is wider than a question: a description needs the measure.
const SHEET_WIDTH: f32 = 568.;

/// What each of git actions' floats drew with.
#[derive(Debug, Default, Clone, Copy)]
pub struct Admissions {
    pub menu: Admission,
    pub sheet: Admission,
    pub work: Admission,
    pub said: Admission,
}

/// What the bar shows of git actions, hashed into its memo.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ActionsInfo {
    /// The linked pull request's number and state.
    pub pr: Option<(u64, PrState)>,
    pub autopilot: Option<bool>,
}

impl State {
    /// What the bar's actions control shows, once the thread's checkout is a repository.
    pub fn actions_bar(&self) -> Option<ActionsInfo> {
        let facts = self.action_facts()?;
        Some(ActionsInfo {
            pr: facts.pr.map(|p| (p.number, p.state)),
            autopilot: super::autopilot::eligible(self).then(|| super::autopilot::active(self)),
        })
    }
}

/// The pull request number's colour: `ok` while it is open, `ink3` once it isn't (DESIGN §11.4).
fn number_ink(th: &Theme, state: PrState) -> rune::Color {
    if state.is_open() { th.ok } else { th.ink3 }
}

/// The linked pull request and its Autopilot control.
pub fn control(th: &Theme, info: &ActionsInfo) -> El {
    let mut out = row().key("git-actions").gap(0.0).center_y();
    if let Some((number, state)) = info.pr {
        out = out.child(
            motion::hover(
                row()
                    .key("git-pr")
                    .role("button")
                    .label(localized!(
                        th,
                        "Pull request #{number}, {}",
                        "Solicitud de cambio #{number}, {}",
                        th.tr(actions::state_text(state))
                    ))
                    .focusable(true)
                    .hit()
                    .h(size::ICON_BUTTON)
                    .px(space::X2)
                    .gap(space::X1 + 2.0)
                    .center_y()
                    .radius(radius::CONTROL),
                th.hover,
            )
            .child(icon::small(&icon::GIT_PULL_REQUEST, number_ink(th, state)))
            .child(text::line(th, format!("#{number}"), text::FIGURE).color(number_ink(th, state)))
            .on_press(|s: &mut State| {
                if !(s.git.open && s.git.tab == Tab::Pr) {
                    s.toggle_panel(Tab::Pr);
                }
            }),
        );
    }
    if let Some(on) = info.autopilot {
        out = out.child(
            row()
                .key("ap-bar")
                .gap(space::X2)
                .center_y()
                .px(space::X2)
                .child(text::line(th, th.tr("Autopilot"), text::UI).color(th.ink2))
                .child(
                    parts::switch(th, "ap-header", on)
                        .label(th.tr("Autopilot"))
                        .on_press(super::autopilot::toggle),
                ),
        );
    }
    out
}

fn admit(s: &mut State, key: &'static str, seat: fn(&mut State) -> (&mut BlurSlot, &mut Admission)) {
    BlurSlot::admit(s, key, seat);
}

fn admit_menu(s: &mut State) {
    admit(s, MENU_GLASS, |s| {
        (&mut s.appearance.blur, &mut s.git.actions.admission.menu)
    });
}

fn admit_sheet(s: &mut State) {
    admit(s, SHEET_GLASS, |s| {
        (&mut s.appearance.blur, &mut s.git.actions.admission.sheet)
    });
}

fn admit_work(s: &mut State) {
    admit(s, WORK_GLASS, |s| {
        (&mut s.appearance.blur, &mut s.git.actions.admission.work)
    });
}

fn admit_said(s: &mut State) {
    admit(s, SAID_GLASS, |s| {
        (&mut s.appearance.blur, &mut s.git.actions.admission.said)
    });
}

/// Git actions' floats: the menu, the sheet, Work on a pull request, the result line.
pub fn overlays(s: &State, th: &Theme) -> Vec<El> {
    let mut out = Vec::new();
    let holder = s.appearance.blur.holder();
    if s.git.actions.menu
        && let Some(facts) = s.action_facts()
    {
        let th = glass::admitted(th, s.git.actions.admission.menu);
        out.push(menu(
            &th,
            MENU_GLASS,
            &MenuAt::Below("tool-visibility".into()),
            entries(s, &facts),
            State::close_actions_menu,
            admit_menu,
        ));
    }
    if s.visible_sheet().is_some() || holder == Some(SHEET_GLASS) {
        out.push(sheet(s, th));
    }
    if s.git.actions.work.is_some() || holder == Some(WORK_GLASS) {
        out.push(work(s, th));
    }
    if let Some(said) = &s.git.actions.said
        && s.selected.as_ref() == Some(&said.thread)
    {
        out.push(said_toast(s, th, &said.text, said.failed));
    }
    out
}

pub(crate) fn entries(s: &State, facts: &Facts) -> Vec<Entry<State>> {
    let mut out = Vec::new();
    for item in actions::items(facts) {
        let action = item.action;
        let key = format!("git-action-{}", item.label.to_lowercase().replace(' ', "-"));
        let label = match action {
            GitAction::Commit => localized!(s, "Commit changes…", "Confirmar cambios…"),
            GitAction::Push => localized!(s, "Push branch…", "Subir rama…"),
            _ => localized!(s, "Create pull request…", "Crear solicitud de cambios…"),
        };
        match item.disabled {
            None => out.push(Entry::item(key, label, move |s: &mut State, _: &mut Tx| {
                s.git_act(action);
            })),
            Some(reason) => {
                out.push(Entry::Disabled {
                    key,
                    label,
                    why: s.tr(reason).into(),
                });
            }
        }
    }
    let forge = s.thread_forge();
    if matches!(forge, Forge::SignedOut | Forge::Missing) {
        out.push(Entry::item(
            "git-connect",
            localized!(s, "Connect GitHub…", "Conectar GitHub…"),
            |s: &mut State, _: &mut Tx| s.git_connect(),
        ));
    } else if let Some(reason) = forge.why() {
        out.push(Entry::Separator);
        out.push(Entry::Heading(s.tr(reason).into()));
    } else if forge.ready() {
        out.push(Entry::Separator);
        out.push(Entry::item(
            "git-work-on-pr",
            s.tr("Work on a pull request"),
            |s: &mut State, _: &mut Tx| s.open_work_on_pr(),
        ));
    }
    out.push(Entry::Separator);
    out.push(Entry::item(
        "git-switch-branch",
        localized!(s, "Switch branch…", "Cambiar de rama…"),
        |s: &mut State, _: &mut Tx| s.open_branch_picker(),
    ));
    out.push(Entry::item(
        "git-open-worktree",
        localized!(s, "Open worktree", "Abrir árbol de trabajo"),
        |s: &mut State, _: &mut Tx| s.open_workspace_menu(),
    ));
    out
}

/// A labelled field in a well. `multi` lets it grow over lines.
fn field(
    th: &Theme,
    key: &str,
    label: &str,
    edit: &rune::TextEdit,
    placeholder: &str,
    multi: Option<(f32, f32)>,
    seat: fn(&mut State) -> &mut rune::TextEdit,
) -> El {
    let mut input = text_input(edit, th.text(if multi.is_some() { text::READ } else { text::UI }))
        .key(key.to_owned())
        .label(label.to_owned())
        .placeholder(placeholder, th.ink3)
        .color(th.ink)
        .w_full()
        .px(space::X3)
        .on_edit(seat)
        // ⌘↩ runs the sheet from its fields too: a field takes Return (and a multi-line one ⌘↩) as
        // its submit before any key handler sees it. Plain Return in a one-line field does nothing.
        .on_submit(|s: &mut State, tx: &mut Tx| {
            if tx.mods().cmd {
                s.run_sheet();
            }
        });
    input = match multi {
        Some((min, max)) => input.min_h(min).max_h(max).py(space::X2),
        None => input.single_line(),
    };
    let well = row().key(format!("{key}-well")).w_full();
    // A single line sits centred in a field-high well.
    let well = if multi.is_none() {
        well.h(size::FIELD).center_y()
    } else {
        well
    };
    glass::well(th, well, radius::CONTROL).child(input)
}

fn subject_seat(s: &mut State) -> &mut rune::TextEdit {
    match &mut s.git.actions.sheet {
        Some(sheet) => &mut sheet.subject,
        None => &mut s.git.scratch,
    }
}

fn body_seat(s: &mut State) -> &mut rune::TextEdit {
    match &mut s.git.actions.sheet {
        Some(sheet) => &mut sheet.body,
        None => &mut s.git.scratch,
    }
}

fn title_seat(s: &mut State) -> &mut rune::TextEdit {
    match &mut s.git.actions.sheet {
        Some(sheet) => &mut sheet.title,
        None => &mut s.git.scratch,
    }
}

fn base_seat(s: &mut State) -> &mut rune::TextEdit {
    match &mut s.git.actions.sheet {
        Some(sheet) => &mut sheet.base,
        None => &mut s.git.scratch,
    }
}

fn pr_body_seat(s: &mut State) -> &mut rune::TextEdit {
    match &mut s.git.actions.sheet {
        Some(sheet) => &mut sheet.pr_body,
        None => &mut s.git.scratch,
    }
}

fn work_seat(s: &mut State) -> &mut rune::TextEdit {
    match &mut s.git.actions.work {
        Some(work) => &mut work.field,
        None => &mut s.git.scratch,
    }
}

fn link_seat(s: &mut State) -> &mut rune::TextEdit {
    &mut s.git.actions.link
}

/// A section's name over its fields.
fn section(th: &Theme, name: &str) -> El {
    text::line(th, name, text::UI_STRONG).color(th.ink2).pt(space::X1)
}

/// What the sheet's branch line says: the branch, and where a pull request would go.
fn branch_line(s: &State, opens_pr: bool) -> Option<String> {
    let status = s.git_status()?;
    let branch = status.branch.clone()?;
    if !opens_pr {
        return Some(branch);
    }
    let base = status
        .base
        .as_deref()
        .map(|b| b.rsplit_once('/').map_or(b, |(_, l)| l));
    Some(match base {
        Some(base) => localized!(s, "{branch} into {base}", "{branch} en {base}"),
        None => branch,
    })
}

pub(crate) fn hook_list(
    s: &State,
    th: &Theme,
    hooks: &ftll_protocol::git::PushHooks,
    style: rune::TextStyle,
) -> El {
    let mut list = col()
        .key("git-push-hooks")
        .gap(space::X2)
        .max_h(space::X6 * 10.0)
        .scroll(rune::ScrollSpec { stick_bottom: false });
    for (i, name) in hooks.names.iter().enumerate() {
        let index = i as u32;
        let preview = s
            .git
            .actions
            .hook_preview
            .as_ref()
            .filter(|(d, j, _)| *d == hooks.digest && *j == index);
        let icon = if preview.is_some() {
            &icon::CHEVRON_DOWN
        } else {
            &icon::CHEVRON_RIGHT
        };
        let request = hooks.clone();
        list = list.child(
            row()
                .key(format!("git-hook-{i}"))
                .role("button")
                .focusable(true)
                .label(name.clone())
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(icon::small(icon, th.ink2))
                .child(text::para(th, name.clone(), style).color(th.ink).shrink())
                .on_press(move |s: &mut State| s.toggle_hook(request.clone(), index)),
        );
        if let Some((_, _, text)) = preview {
            list = list.child(
                text::para(th, text.clone(), style)
                    .key("git-hook-preview")
                    .pl(space::X6)
                    .color(th.ink2),
            );
        }
    }
    list
}

pub(crate) fn hook_prompt(
    s: &State,
    th: &Theme,
    hooks: &ftll_protocol::git::PushHooks,
    running: bool,
    remember: (bool, impl Fn(&mut State) + 'static),
    (open_thread, cancel): (Option<El>, impl Fn(&mut State) + 'static),
    approve: impl Fn(&mut State, ftll_protocol::git::HookChoice) + Clone + 'static,
) -> El {
    use ftll_protocol::git::HookChoice;
    let list = hook_list(s, th, hooks, text::CODE);
    let inbox = open_thread.is_some();
    let (always, toggle) = remember;
    let button = |choice: HookChoice, key: &'static str, tone| {
        let approve = approve.clone();
        let label = match choice {
            HookChoice::Skip => th.tr(choice.label()).to_owned(),
            _ if inbox => localized!(th, "Allow push", "Permitir envío"),
            _ => localized!(th, "Allow and push", "Permitir y subir"),
        };
        parts::Button::new(label)
            .tone(tone)
            .look(if running { Look::Disabled } else { Look::Rest })
            .build(th)
            .key(key)
            .on_press(move |s: &mut State| approve(s, choice))
    };
    let machine = hooks
        .thread
        .as_ref()
        .and_then(|id| s.store.shell.thread(id))
        .and_then(|t| t.machine.as_ref())
        .map(|id| crate::machines::name_of(s, id));
    let description = if let Some(machine) = machine
        && hooks.names.len() == 1
        && hooks.preview.is_some()
    {
        localized!(
            th,
            "The repository runs this script on {machine} before pushing.",
            "El repositorio ejecuta este script en {machine} antes de subir los cambios."
        )
    } else {
        localized!(
            th,
            "Git runs these hooks when you push to {}. Expand a hook to inspect it.",
            "Git ejecuta estos hooks al subir cambios a {}. Despliega uno para examinarlo.",
            hooks.destination
        )
    };
    col()
        .gap(space::X3)
        .children(
            hooks
                .preview
                .as_ref()
                .map(|preview| super::review_push::outgoing(th, preview, inbox)),
        )
        .child(list)
        .child(text::para(th, description, text::ACTIVITY).color(th.ink2))
        .child(
            row()
                .gap(space::X2)
                .center_y()
                .child(
                    parts::switch(th, "git-hook-always", always)
                        .label(th.tr(HookChoice::Always.label()))
                        .checked(always)
                        .on_press(move |s: &mut State| {
                            if !running {
                                toggle(s);
                            }
                        }),
                )
                .child(
                    text::para(th, th.tr(HookChoice::Always.label()), text::UI)
                        .color(th.ink)
                        .shrink(),
                ),
        )
        .child(
            parts::sheet_actions(th)
                .children(open_thread)
                .child(button(HookChoice::Skip, "git-hook-skip", Tone::Quiet))
                .child(el().grow(1.0))
                .child(
                    theme::button(
                        th,
                        "git-sheet-cancel",
                        th.tr(if inbox { "Deny" } else { "Cancel" }),
                        Tone::Quiet,
                    )
                    .on_press(cancel),
                )
                .child(button(
                    if always {
                        HookChoice::Always
                    } else {
                        HookChoice::Once
                    },
                    "git-hook-allow",
                    Tone::Primary,
                )),
        )
}

fn sheet(s: &State, th: &Theme) -> El {
    let th = glass::admitted(th, s.git.actions.admission.sheet);
    let th = &th;
    let panel = s.visible_sheet().map(|sheet| {
        let commit = matches!(sheet.action, GitAction::Commit | GitAction::CommitPush);
        let heading;
        let title = if sheet.connect {
            th.tr("Connect GitHub")
        } else if sheet.hooks.as_ref().is_some_and(|h| h.names.len() == 1) {
            heading = localized!(th, "Run pre-push hook?", "¿Ejecutar el hook de pre-push?");
            &heading
        } else if sheet.hooks.is_some() {
            th.tr("Run Git hooks for this push?")
        } else if sheet.action == GitAction::Push {
            heading = localized!(th, "Push preview", "Vista previa del envío");
            &heading
        } else if commit {
            heading = if sheet.writing {
                localized!(th, "Writing commit message", "Escribiendo mensaje de commit")
            } else {
                localized!(th, "Commit changes", "Confirmar cambios")
            };
            &heading
        } else if sheet.action == ftll_protocol::git::GitAction::CreatePr {
            th.tr("Create pull request")
        } else {
            th.tr(actions::label(sheet.action))
        };
        let create = sheet.action == ftll_protocol::git::GitAction::CreatePr && sheet.hooks.is_none();
        let writing = sheet.writing;
        let hint = if writing { th.tr("Writing") } else { "" };
        let review = commit || sheet.connect || sheet.action == GitAction::Push || sheet.hooks.is_some();
        let mut body = col()
            .key("git-sheet")
            .role("dialog")
            .label(title)
            .w(if create && !review { 576. } else { SHEET_WIDTH })
            .padding(if review { 28. } else { space::X6 })
            .gap(if review { 21. } else { space::X3 })
            .modal(true, |s: &mut State| s.close_sheet())
            .child(
                text::para(
                    th,
                    title,
                    if review {
                        text::IMAGE_TITLE
                    } else if create {
                        brand::geist(24., 480., 36.)
                    } else {
                        text::TITLE
                    },
                )
                .color(th.ink),
            );
        if let Some(hooks) = &sheet.hooks {
            let body = body.child(hook_prompt(
                s,
                th,
                hooks,
                sheet.running,
                (sheet.remember_hooks, |s| {
                    if let Some(sheet) = &mut s.git.actions.sheet {
                        sheet.remember_hooks = !sheet.remember_hooks;
                    }
                }),
                (None, State::close_sheet),
                |s, choice| s.submit_sheet(Some(choice)),
            ));
            return glass::sheet(
                th,
                el().key(SHEET_GLASS)
                    .on_mount(|s: &mut State, _: &mut Tx| admit_sheet(s)),
            )
            .child(body);
        }
        if review {
            let contents = if sheet.connect {
                connect(s, th)
            } else if commit {
                commit_form(s, th, sheet)
            } else {
                super::review_push::preview(th, sheet)
            };
            return glass::sheet(
                th,
                el().key(SHEET_GLASS)
                    .on_mount(|s: &mut State, _: &mut Tx| admit_sheet(s)),
            )
            .child(body.child(contents));
        }
        if !create && let Some(line) = branch_line(s, sheet.action.opens_pr()) {
            body = body.child(
                row()
                    .key("git-sheet-branch")
                    .gap(space::X1 + 2.0)
                    .center_y()
                    .child(icon::small(&icon::GIT_BRANCH, th.ink3))
                    .child(text::line(th, line, text::CODE).color(th.ink2)),
            );
        }
        if sheet.action.commits() {
            body = body
                .child(section(th, th.tr("Commit message")))
                .child(field(
                    th,
                    "git-subject",
                    th.tr("Commit subject"),
                    &sheet.subject,
                    if writing {
                        hint
                    } else {
                        th.tr("What the commit does")
                    },
                    None,
                    subject_seat,
                ))
                .child(field(
                    th,
                    "git-body",
                    th.tr("Commit body"),
                    &sheet.body,
                    th.tr("Details, optional"),
                    Some((space::X10 + space::X6, 140.0)),
                    body_seat,
                ));
        }
        if sheet.action.opens_pr() {
            body = body
                .child(section(
                    th,
                    if create {
                        th.tr("Title")
                    } else {
                        th.tr("Pull request")
                    },
                ))
                .child(field(
                    th,
                    "git-pr-title",
                    th.tr("Pull request title"),
                    &sheet.title,
                    if writing { hint } else { th.tr("Title") },
                    None,
                    title_seat,
                ));
            if create {
                body = body.child(section(th, th.tr("Base branch"))).child(
                    row()
                        .key("git-sheet-branch")
                        .w_full()
                        .gap(space::X2)
                        .center_y()
                        .child(el().grow(1.).shrink().child(field(
                            th,
                            "git-pr-base",
                            th.tr("Base branch"),
                            &sheet.base,
                            th.tr("Repository default"),
                            None,
                            base_seat,
                        )))
                        .child(
                            parts::icon_button(th, &icon::CHEVRON_DOWN, th.tr("Choose a base branch"))
                                .key("git-pr-bases")
                                .on_press(State::choose_pr_base),
                        ),
                );
                if let Some(bases) = &sheet.bases {
                    let mut options = col().w_full().scroll(Default::default()).max_h(space::X12 * 2.);
                    for (i, name) in bases.iter().enumerate() {
                        let value = name.clone();
                        options = options.child(
                            theme::button(th, &format!("git-pr-base-{i}"), name, Tone::Quiet).on_press(
                                move |s: &mut State| {
                                    if let Some(sheet) = &mut s.git.actions.sheet {
                                        sheet.base = rune::TextEdit::new(&value);
                                        sheet.bases = None;
                                    }
                                },
                            ),
                        );
                    }
                    body = body.child(options);
                }
                body = body.child(section(th, th.tr("Description")));
            }
            body = body
                .child(field(
                    th,
                    "git-pr-body",
                    th.tr("Pull request description"),
                    &sheet.pr_body,
                    th.tr("Description"),
                    Some((space::X10 * 2.0 + space::X4, 220.0)),
                    pr_body_seat,
                ))
                .child(
                    row()
                        .key("git-pr-draft-row")
                        .gap(space::X2)
                        .center_y()
                        .child(
                            parts::switch(th, "git-pr-draft", sheet.draft)
                                .label(th.tr("Create as draft"))
                                .on_press(|s: &mut State| s.toggle_pr_draft()),
                        )
                        .child(text::line(th, th.tr("Create as draft"), text::UI).color(th.ink2)),
                );
        }
        let status = if writing {
            Some(
                row()
                    .key("git-sheet-status")
                    .gap(space::X2)
                    .center_y()
                    .child(parts::mark(th, Status::Running))
                    .child(
                        text::line(th, th.tr("The text model is writing a message"), text::UI).color(th.ink2),
                    ),
            )
        } else if let Some(error) = &sheet.error {
            Some(
                row()
                    .key("git-sheet-status")
                    .gap(space::X2)
                    .center_y()
                    .child(parts::mark(th, Status::Failed))
                    .child(text::para(th, error.clone(), text::UI).color(th.fail).shrink()),
            )
        } else {
            sheet.unwritten.as_ref().map(|why| {
                let thread = sheet.thread.clone();
                row()
                    .key("git-sheet-status")
                    .w_full()
                    .gap(space::X2)
                    .center_y()
                    .child(
                        text::para(th, why.clone(), text::UI)
                            .color(th.ink2)
                            .grow(1.0)
                            .shrink()
                            .wrap_anywhere(),
                    )
                    .child(
                        theme::button(th, "git-text-model", th.tr("Text model"), Tone::Secondary)
                            .on_press(move |s: &mut State| s.open_text_model(&thread)),
                    )
            })
        };
        body = body.children(status);
        let look = if sheet.running {
            Look::Busy
        } else if sheet.ready() {
            Look::Rest
        } else {
            Look::Disabled
        };
        let run = parts::Button::new(title)
            .tone(Tone::Primary)
            .keys(Keys::Text("⌘↩"))
            .look(look)
            .build(th)
            .key("git-sheet-run")
            .on_press(|s: &mut State| s.run_sheet());
        let mut again = theme::button(th, "git-sheet-again", th.tr("Write again"), Tone::Quiet);
        again = if writing || sheet.running {
            again.opacity(0.4).disabled(true)
        } else {
            again.on_press(|s: &mut State| s.write_again())
        };
        body = body.child(
            parts::sheet_actions(th)
                .children((sheet.action != ftll_protocol::git::GitAction::Push).then_some(again))
                .child(el().grow(1.0))
                .child(
                    theme::button_keys(
                        th,
                        "git-sheet-cancel",
                        th.tr("Cancel"),
                        Tone::Quiet,
                        Keys::Text("esc"),
                    )
                    .on_press(|s: &mut State| s.close_sheet()),
                )
                .child(run),
        );
        glass::sheet(
            th,
            el().key(SHEET_GLASS)
                .on_mount(|s: &mut State, _: &mut Tx| admit_sheet(s)),
        )
        .child(body)
    });
    glass::float_layer(th, "git-sheet-layer", panel, |place| {
        place.absolute(0.0, 0.0).w_full().h_full().center()
    })
    .raise()
}

fn work(s: &State, th: &Theme) -> El {
    let th = glass::admitted(th, s.git.actions.admission.work);
    let th = &th;
    let panel = s.git.actions.work.as_ref().map(|work| {
        if let Some(setup) = &work.setup {
            return glass::dialog(
                th,
                el().key(WORK_GLASS).on_mount(|s: &mut State, _| admit_work(s)),
            )
            .child(crate::pulls::work::body(th, work, setup));
        }
        let mut body = col()
            .key("work-on-pr")
            .role("dialog")
            .label(th.tr("Work on a pull request"))
            .w(size::DIALOG)
            .padding(space::X6)
            .gap(space::X3)
            .modal(true, |s: &mut State| s.close_work_on_pr())
            .child(text::para(th, th.tr("Work on a pull request"), text::TITLE).color(th.ink))
            .child(
                text::para(
                    th,
                    th.tr("FTLL checks its branch out in a new worktree and opens a thread there."),
                    text::READ,
                )
                .color(th.ink2),
            );
        let input = text_input(&work.field, th.text(text::UI))
            .key("work-on-pr-field")
            .label(th.tr("Pull request number or URL"))
            .placeholder(th.tr("Number or URL"), th.ink3)
            .color(th.ink)
            .w_full()
            .px(space::X3)
            .single_line()
            .on_edit(work_seat)
            .on_submit(|s: &mut State, _| s.find_pr());
        let find = if work.finding {
            parts::Button::new(th.tr("Find"))
                .look(Look::Busy)
                .build(th)
                .key("work-on-pr-find")
        } else {
            theme::button(th, "work-on-pr-find", th.tr("Find"), Tone::Secondary)
                .on_press(|s: &mut State| s.find_pr())
        };
        body = body.child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(
                    glass::well(
                        th,
                        row().key("work-on-pr-well").grow(1.0).h(size::FIELD).center_y(),
                        radius::CONTROL,
                    )
                    .child(input),
                )
                .child(find),
        );
        if let Some(pr) = &work.found {
            let by = pr
                .author
                .as_ref()
                .map(|a| localized!(th, ", by {a}", ", de {a}"))
                .unwrap_or_default();
            body = body.child(
                col()
                    .key("work-on-pr-found")
                    .w_full()
                    .gap(space::X1)
                    .py(space::X1)
                    .child(
                        row()
                            .gap(space::X2)
                            .center_y()
                            .child(
                                text::line(th, format!("#{}", pr.number), text::FIGURE)
                                    .color(number_ink(th, pr.state)),
                            )
                            .child(
                                text::clipped(th, pr.title.clone(), text::UI_STRONG)
                                    .color(th.ink)
                                    .shrink(),
                            ),
                    )
                    .child(
                        text::line(
                            th,
                            localized!(th, "{} into {}{by}", "{} en {}{by}", pr.head, pr.base),
                            text::FIGURE,
                        )
                        .color(th.ink3),
                    )
                    .child(
                        text::line(
                            th,
                            localized!(
                                th,
                                "+{} -{} in {} files",
                                "+{} -{} en {} archivos",
                                pr.additions,
                                pr.deletions,
                                pr.files
                            ),
                            text::FIGURE,
                        )
                        .color(th.ink3),
                    ),
            );
        }
        if let Some(error) = &work.error {
            body = body.child(
                text::para(th, error.clone(), text::UI)
                    .key("work-on-pr-error")
                    .color(th.fail),
            );
        }
        let look = if work.making {
            Look::Busy
        } else if work.found.is_some() {
            Look::Rest
        } else {
            Look::Disabled
        };
        body = body.child(
            parts::sheet_actions(th)
                .child(
                    theme::button_keys(
                        th,
                        "work-on-pr-cancel",
                        th.tr("Cancel"),
                        Tone::Quiet,
                        Keys::Text("esc"),
                    )
                    .on_press(|s: &mut State| s.close_work_on_pr()),
                )
                .child(
                    parts::Button::new(th.tr("Make thread"))
                        .tone(Tone::Primary)
                        .look(look)
                        .build(th)
                        .key("work-on-pr-make")
                        .on_press(|s: &mut State| s.work_on_pr()),
                ),
        );
        glass::sheet(
            th,
            el().key(WORK_GLASS)
                .on_mount(|s: &mut State, _: &mut Tx| admit_work(s)),
        )
        .child(body)
    });
    glass::float_layer(th, "work-on-pr-layer", panel, |place| {
        place.absolute(0.0, 0.0).w_full().h_full().center()
    })
    .raise()
}

fn said_toast(s: &State, th: &Theme, message: &str, failed: bool) -> El {
    let th = glass::admitted(th, s.git.actions.admission.said);
    let th = &th;
    let t = glass::toast(
        th,
        col()
            .key(SAID_GLASS)
            .w(size::TOAST)
            .on_mount(|s: &mut State, _: &mut Tx| admit_said(s)),
    )
    .child(
        row()
            .key("git-said")
            .role("status")
            .label(message.to_owned())
            .w_full()
            .pl(space::X4)
            .pr(space::X2)
            .py(space::X2)
            .gap(space::X3)
            .center_y()
            .child(parts::mark(
                th,
                if failed { Status::Failed } else { Status::Done },
            ))
            .child(text::para(th, message, text::UI).color(th.ink).grow(1.0).shrink())
            .child(
                theme::button(th, "git-said-dismiss", th.tr("Dismiss"), Tone::Quiet)
                    .on_press(|s: &mut State| s.dismiss_said()),
            ),
    );
    motion::rise(t)
        .pin(None, Some(size::BAR + space::X3), Some(space::X4), None)
        .raise()
}

/// One fact of the pull request: its name at the left, the value at the right.
pub(super) fn fact(th: &Theme, key: &str, name: &str, value: El) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .min_h(size::ROW + space::X1)
        .px(space::X3)
        .gap(space::X2)
        .center_y()
        .child(text::line(th, name, text::UI).color(th.ink2))
        .child(el().grow(1.0))
        .child(value)
}

/// Facts in one quiet card, a hairline between each.
pub(super) fn facts(th: &Theme, key: &str, rows: Vec<El>) -> El {
    let mut card = glass::card(th, col().key(key.to_owned()).w_full());
    for (at, row_) in rows.into_iter().enumerate() {
        card = card.child(if at == 0 {
            row_
        } else {
            row_.border_sides(glass::TOP, th.line)
        });
    }
    card
}

fn checks_of(checks: PrChecks) -> (Status, &'static str) {
    match checks {
        PrChecks::Pending => (Status::Running, "Running"),
        PrChecks::Passing => (Status::Done, "Passing"),
        PrChecks::Failing => (Status::Failed, "Failing"),
        PrChecks::None => (Status::Idle, "None reported"),
    }
}

fn review_of(review: PrReview) -> &'static str {
    match review {
        PrReview::Approved => "Approved",
        PrReview::ChangesRequested => "Changes requested",
        PrReview::None => "No review yet",
    }
}

fn check_row(th: &Theme, key: &str, mark: Status, name: &str, detail: String) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .min_h(34.)
        .gap(10.)
        .center_y()
        .child(parts::mark(th, mark))
        .child(
            text::clipped(th, name, brand::geist(13., 400., 21.))
                .color(th.ink)
                .grow(1.)
                .shrink(),
        )
        .child(text::line(th, detail, font::META).color(th.ink2))
}

fn check_detail(th: &Theme, check: &ftll_protocol::git::ThreadCheck, now: i64) -> (Status, String) {
    use ftll_protocol::pulls::CheckOutcome;
    let (mark, label) = match check.outcome {
        CheckOutcome::Passed => (Status::Done, "Passed"),
        CheckOutcome::Failed => (Status::Failed, "Failed"),
        CheckOutcome::Pending => (Status::Running, "Running"),
        CheckOutcome::Quiet => (Status::Idle, "Skipped or neutral"),
    };
    let mut detail = th.tr(label).to_owned();
    let end = check
        .completed
        .or((check.outcome == CheckOutcome::Pending).then_some(now));
    if let (Some(start), Some(end)) = (check.started, end)
        && let Some(ms) = end.checked_sub(start).filter(|t| *t >= 0)
    {
        let sec = ms / 1000;
        if sec < 60 {
            detail.push_str(&format!(" · {sec}s"));
        } else {
            detail.push_str(&format!(" · {}m {}s", sec / 60, sec % 60));
        }
    }
    (mark, detail)
}

fn unlinked(s: &State, th: &Theme) -> El {
    use ftll_protocol::git::Forge;
    let forge = s.thread_forge();
    let (title, hint) = match forge {
        Forge::Ready { .. } => (
            "No linked pull request",
            "Link an existing pull request or create one from this branch.",
        ),
        Forge::Unknown => ("Pull requests", "Checking availability on this machine."),
        Forge::GlabMissing | Forge::GlabSignedOut => ("Connect GitLab", forge.why().unwrap_or_default()),
        Forge::CommanderSignedOut => (
            "Connect GitHub",
            "Sign in to GitHub on the Construct or set github.token in Settings.",
        ),
        _ => ("Connect GitHub", forge.why().unwrap_or_default()),
    };
    let mut body = col()
        .key("pr-unlinked")
        .w_full()
        .grow(1.)
        .center()
        .gap(space::X4)
        .pb(space::X10)
        .child(icon::icon(&icon::GIT_PULL_REQUEST, th.ink2).size(icon::RAIL, icon::RAIL))
        .child(text::para(th, th.tr(title), brand::PAGE_TITLE).color(th.ink))
        .child(
            text::para(th, th.tr(hint), brand::geist(15., 400., 23.))
                .color(th.ink2)
                .max_w(505.),
        );
    if !forge.ready() {
        return body.child(
            theme::button(th, "pr-recheck", th.tr("Check again"), Tone::Secondary)
                .on_press(State::check_forge_again),
        );
    }
    if let Some(item) = s
        .action_facts()
        .and_then(|f| actions::items(&f).into_iter().find(|a| a.action.opens_pr()))
    {
        if let Some(reason) = item.disabled {
            body = body.child(text::para(th, th.tr(reason), text::UI).color(th.ink2));
        } else {
            body = body.child(
                theme::button(th, "pr-create", th.tr("Create pull request"), Tone::Secondary)
                    .on_press(move |s: &mut State| s.git_act(item.action)),
            );
        }
    }
    body.child(
        row()
            .w_full()
            .max_w(360.)
            .gap(space::X2)
            .center_y()
            .child(
                glass::well(
                    th,
                    row()
                        .key("pr-link-well")
                        .grow(1.)
                        .shrink()
                        .h(size::FIELD)
                        .center_y(),
                    radius::CONTROL,
                )
                .child(
                    text_input(&s.git.actions.link, th.text(text::UI))
                        .key("pr-link-field")
                        .label(th.tr("Pull request number or URL"))
                        .placeholder(th.tr("Number or URL"), th.ink3)
                        .color(th.ink)
                        .w_full()
                        .px(space::X3)
                        .single_line()
                        .on_edit(link_seat)
                        .on_submit(|s: &mut State, _| s.link_pr()),
                ),
            )
            .child(theme::button(th, "pr-link", th.tr("Link"), Tone::Secondary).on_press(State::link_pr)),
    )
    .children(s.git.actions.link_error.as_ref().map(|error| {
        text::para(th, error.clone(), text::UI)
            .key("pr-link-error")
            .color(th.fail)
    }))
    .child(
        theme::button(th, "pr-work", th.tr("Work on a pull request"), Tone::Quiet)
            .on_press(State::open_work_on_pr),
    )
}

/// The linked PR from the last sync. Nothing here starts an extra GitHub read on mount.
pub(crate) fn linked_card(s: &State, th: &Theme) -> Option<El> {
    let pr = s.thread_pr()?;
    let p = brand::palette(th);
    let number = format!("#{}", pr.number);
    let state = if s.merge_ready() {
        localized!(th, "Ready to merge", "Listo para fusionar")
    } else {
        th.tr(actions::state_text(pr.state)).to_owned()
    };
    let files = inspector::page(s).map(|page| (page.files.len(), page.row.additions, page.row.deletions));
    Some(
        motion::hover(
            col()
                .key("linked-pr")
                .role("button")
                .hit()
                .focusable(true)
                .label(format!("{number} {}", pr.title))
                .w_full()
                .mt(16.)
                .px(16.)
                .py(12.)
                .gap(8.)
                .radius(brand::RADIUS_PROJECT)
                .border(1., th.line)
                .fill(ftll_design::theme::code::bar(th))
                .child(
                    row()
                        .w_full()
                        .gap(9.)
                        .center_y()
                        .child(icon::icon(&icon::GIT_PULL_REQUEST, p.sage))
                        .child(text::line(th, number, text::UI).color(p.sage))
                        .child(
                            text::clipped(th, &pr.title, brand::geist(14., 500., 22.))
                                .color(th.ink)
                                .grow(1.)
                                .shrink(),
                        )
                        .child(icon::small(&icon::CHEVRON_RIGHT, th.ink3)),
                )
                .child(
                    row()
                        .w_full()
                        .pl(25.)
                        .center_y()
                        .gap(10.)
                        .child(
                            text::clipped(th, state, text::UI)
                                .color(th.ink2)
                                .grow(1.)
                                .shrink(),
                        )
                        .children(files.map(|(n, adds, dels)| {
                            row()
                                .gap(9.)
                                .center_y()
                                .child(
                                    text::line(th, localized!(th, "{n} files", "{n} archivos"), text::UI)
                                        .color(th.ink3),
                                )
                                .child(crate::thread::diff::counts(th, adds, dels))
                        })),
                ),
            th.hover,
        )
        .on_press(|s: &mut State| s.toggle_panel(Tab::Pr)),
    )
}

pub fn tab(s: &State, th: &Theme) -> El {
    let mut out = col()
        .key("pr-tab")
        .scroll(Default::default())
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .px(22.)
        .py(15.);
    let Some(pr) = s.thread_pr() else {
        return out.child(unlinked(s, th));
    };
    if let Some(settings) = super::autopilot::settings_panel(s, th) {
        return out.child(settings);
    }
    let page = inspector::page(s);
    out = out
        .child(inspector::header(th, pr))
        .children(page.map(|page| inspector::summary(th, page)));
    let (mark, state) = checks_of(pr.checks);
    let count = pr.check_rows.len();
    if count > 0 {
        let title = if pr.more_checks == 0
            && pr.checks == PrChecks::Passing
            && count > 1
            && pr
                .check_rows
                .iter()
                .all(|c| c.outcome == ftll_protocol::pulls::CheckOutcome::Passed)
        {
            localized!(
                th,
                "All {count} checks passed",
                "Se superaron las {count} comprobaciones"
            )
        } else {
            format!("{} · {}", th.tr("Checks"), th.tr(state))
        };
        out = out.child(
            row()
                .w_full()
                .h(48.)
                .gap(10.)
                .center_y()
                .border_sides(glass::TOP, th.line)
                .child(parts::mark(th, mark))
                .child(text::line(th, title, brand::geist(14., 500., 22.)).color(th.ink)),
        );
    }
    let now = s.sidebar.now();
    for (i, check) in pr.check_rows.iter().enumerate() {
        let (mark, detail) = check_detail(th, check, now);
        out = out.child(check_row(th, &format!("pr-check-{i}"), mark, &check.name, detail));
    }
    if pr.check_rows.is_empty() || pr.more_checks > 0 {
        let (mark, label) = checks_of(pr.checks);
        let name = if pr.more_checks == 0 {
            th.tr("Checks").to_owned()
        } else {
            localized!(th, "{} more checks", "{} comprobaciones más", pr.more_checks)
        };
        out = out.child(check_row(th, "pr-checks", mark, &name, th.tr(label).into()));
    }
    let requested = !pr.requested.is_empty();
    let (mark, title) = match pr.review {
        PrReview::Approved => (Status::Done, review_of(pr.review)),
        PrReview::ChangesRequested => (Status::Waiting, review_of(pr.review)),
        PrReview::None if requested => (Status::Running, "Review requested"),
        PrReview::None => (Status::Idle, review_of(pr.review)),
    };
    let value = if requested {
        format!("{} · {}", th.tr(title), pr.requested.join(", "))
    } else {
        th.tr(title).to_owned()
    };
    out = out.child(
        inspector::status(th, th.tr("Review"), &value, mark)
            .key("pr-review")
            .mt(12.),
    );
    if let Some(status) = s.git_status() {
        let (mark, label) = if status.changed() == 0 {
            (Status::Done, localized!(th, "Clean", "Limpio"))
        } else {
            (
                Status::Idle,
                localized!(th, "{} changed", "{} con cambios", status.changed()),
            )
        };
        out = out.child(inspector::status(
            th,
            &localized!(th, "Working tree", "Árbol de trabajo"),
            &label,
            mark,
        ));
    }
    if let Some(page) = page {
        use ftll_protocol::pulls::Mergeable;
        let (mark, label) = match page.mergeable {
            Mergeable::Clean => (Status::Done, localized!(th, "None", "Ninguno")),
            Mergeable::Conflicting => (Status::Failed, localized!(th, "Conflicts", "Conflictos")),
            Mergeable::Behind => (Status::Idle, localized!(th, "Behind base", "Rama atrasada")),
            Mergeable::Blocked => (Status::Idle, localized!(th, "Blocked", "Bloqueado")),
            Mergeable::Unknown => (Status::Idle, localized!(th, "Unknown", "Desconocido")),
        };
        out = out.child(inspector::status(
            th,
            &localized!(th, "Merge conflicts", "Conflictos de fusión"),
            &label,
            mark,
        ));
    }
    let number = pr.number;
    let mut actions = row()
        .key("pr-actions")
        .w_full()
        .center_y()
        .gap(4.)
        .flex_wrap()
        .border_sides(glass::TOP, th.line)
        .pt(8.)
        .child(
            theme::button(th, "pr-files", th.tr("View files"), Tone::Quiet).on_press(move |s: &mut State| {
                if let Some(project) = s.current_project() {
                    s.open_linked_files(project, number);
                }
            }),
        );
    if !super::autopilot::active(s) && (pr.state.is_open() || pr.watch) {
        let label = if pr.watch { "Stop watching" } else { "Watch checks" };
        actions = actions.child(
            theme::button(th, "pr-watch", th.tr(label), Tone::Quiet)
                .label(th.tr("Send failing checks and new comments to the agent"))
                .on_press(State::toggle_pr_watch),
        );
    }
    actions = actions
        .child(
            theme::button(th, "pr-all", th.tr("All pull requests"), Tone::Quiet).on_press(|s: &mut State| {
                s.pulls.kind = crate::pulls::Kind::Pulls;
                s.open_pulls_here();
            }),
        )
        .child(theme::button(th, "pr-unlink", th.tr("Unlink"), Tone::Quiet).on_press(State::unlink_pr));
    out = out.child(actions).children(super::autopilot::panel(s, th));
    let can_merge = s.merge_ready();
    let mut foot = row()
        .w_full()
        .min_h(66.)
        .px(16.)
        .gap(8.)
        .center_y()
        .border_sides(glass::TOP, th.line);
    if can_merge {
        foot = foot
            .child(icon::icon(&icon::GIT_BRANCH, brand::palette(th).sage))
            .child(
                text::clipped(
                    th,
                    localized!(th, "Ready to merge", "Listo para fusionar"),
                    brand::geist(14., 500., 22.),
                )
                .color(th.ink)
                .shrink(),
            );
    }
    foot = foot
        .child(el().grow(1.))
        .child(theme::button(th, "pr-refresh", th.tr("Refresh"), Tone::Quiet).on_press(State::refresh_pr));
    if can_merge {
        foot = foot.child(
            parts::Button::new(localized!(th, "Merge pull request…", "Fusionar solicitud…"))
                .tone(Tone::Primary)
                .build_paper(th)
                .key("pr-merge")
                .on_press(inspector::review),
        );
    }
    col().w_full().grow(1.).min_h(0.).child(out).child(foot)
}

fn connect(s: &State, th: &Theme) -> El {
    let machine = crate::machines::thread::of_selected(s).map_or_else(
        || th.tr("This Mac").to_owned(),
        |m| crate::machines::name_of(s, &m),
    );
    let help = if s.thread_forge() == Forge::Missing {
        localized!(
            th,
            "Install GitHub CLI on {machine}, then sign in to open pull requests from this branch.",
            "Instala GitHub CLI en {machine} e inicia sesión para abrir solicitudes de cambios desde esta rama."
        )
    } else {
        localized!(
            th,
            "Sign in to GitHub CLI on {machine} to open pull requests from this branch.",
            "Inicia sesión en GitHub CLI en {machine} para abrir solicitudes de cambios desde esta rama."
        )
    };
    let p = brand::palette(th);
    col()
        .w_full()
        .gap(21.)
        .child(text::para(th, help, text::REPLY).color(p.foreground))
        .child(
            row()
                .w_full()
                .px(16.)
                .py(14.)
                .fill(p.well)
                .radius(brand::RADIUS_FIELD)
                .border(1., p.border)
                .child(text::line(th, "gh auth login", brand::CODE).color(p.foreground)),
        )
        .child(
            super::workspace::footer(th)
                .child(
                    theme::button(th, "git-sheet-cancel", th.tr("Cancel"), Tone::Quiet)
                        .on_press(State::close_sheet),
                )
                .child(
                    theme::button_keys(
                        th,
                        "git-verify",
                        th.tr("Check again"),
                        Tone::Primary,
                        Keys::Return,
                    )
                    .on_press(State::check_forge_again),
                ),
        )
}

fn commit_form(s: &State, th: &Theme, sheet: &actions::Sheet) -> El {
    let p = brand::palette(th);
    let mut form = col().w_full().gap(21.);
    let mut footer = super::workspace::footer(th).child(
        theme::button(th, "git-sheet-cancel", th.tr("Cancel"), Tone::Quiet).on_press(State::close_sheet),
    );
    let n = sheet.files.len();
    let writing = sheet.writing;
    if writing || sheet.reading.is_some() {
        let label = match n {
            0 => localized!(th, "Reading changed files…", "Leyendo archivos modificados…"),
            1 => localized!(th, "Reading 1 changed file…", "Leyendo 1 archivo modificado…"),
            _ => localized!(
                th,
                "Reading {n} changed files…",
                "Leyendo {n} archivos modificados…"
            ),
        };
        form = form.child(
            row()
                .w_full()
                .gap(10.)
                .center_y()
                .child(parts::mark(th, Status::Running))
                .child(text::line(th, label, text::TURN_DETAIL).color(p.muted_foreground)),
        );
    }
    if !writing {
        let mut message = col()
            .gap(8.)
            .w_full()
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(
                        text::line(th, th.tr("Commit message"), brand::geist(14., 500., 21.))
                            .color(p.foreground),
                    )
                    .child(el().grow(1.))
                    .child(
                        theme::button(th, "git-details", th.tr("Details"), Tone::Quiet).on_press(
                            |s: &mut State| {
                                if let Some(form) = &mut s.git.actions.sheet {
                                    form.details = !form.details;
                                }
                            },
                        ),
                    )
                    .child(
                        theme::button(th, "git-sheet-again", th.tr("Write again"), Tone::Quiet)
                            .disabled(sheet.running || sheet.files.is_empty())
                            .on_press(State::write_again),
                    ),
            )
            .child(field(
                th,
                "git-subject",
                th.tr("Commit subject"),
                &sheet.subject,
                th.tr("What the commit does"),
                None,
                subject_seat,
            ));
        if sheet.details || !sheet.body.text.is_empty() {
            message = message.child(field(
                th,
                "git-body",
                th.tr("Commit body"),
                &sheet.body,
                th.tr("Details, optional"),
                Some((64., 100.)),
                body_seat,
            ));
        }
        form = form.child(message);
    }
    if n > 0 {
        let mut files = col()
            .key("git-files")
            .w_full()
            .max_h(if writing { 280. } else { 138. })
            .scroll(rune::ScrollSpec { stick_bottom: false });
        for (i, file) in sheet.files.iter().enumerate() {
            let entry = if writing {
                row()
                    .w_full()
                    .h(70.)
                    .gap(10.)
                    .center_y()
                    .border_sides(glass::TOP, p.border)
                    .child(
                        text::clipped(th, &file.path, text::TURN_TITLE)
                            .color(p.foreground)
                            .grow(1.)
                            .shrink(),
                    )
                    .child(text::line(th, format!("+{}", file.additions), brand::CODE).color(p.live))
                    .child(text::line(th, format!("−{}", file.deletions), brand::CODE).color(p.destructive))
            } else {
                super::workspace::check(th, &format!("git-file-{i}"), &file.path, file.checked)
                    .min_h(35.)
                    .w_full()
                    .disabled(sheet.running)
                    .on_press(move |s: &mut State| {
                        if let Some(row) = s
                            .git
                            .actions
                            .sheet
                            .as_mut()
                            .and_then(|sheet| sheet.files.get_mut(i))
                        {
                            row.checked = !row.checked;
                        }
                    })
            };
            files = files.child(entry);
        }
        form = form.child(files);
    }
    if writing {
        footer = footer.child(
            theme::button_keys(
                th,
                "git-manual",
                &localized!(th, "Write manually", "Escribir a mano"),
                Tone::Primary,
                Keys::Return,
            )
            .on_press(State::write_manually),
        );
    } else {
        if s.git_status()
            .is_some_and(|st| st.remote.is_some() && st.behind == 0)
        {
            form = form.child(parts::segmented_on(
                th,
                "git-commit-kind",
                &[th.tr("Commit"), th.tr("Commit and push")],
                usize::from(sheet.action == GitAction::CommitPush),
                |s: &mut State, i| {
                    if let Some(sheet) = s.git.actions.sheet.as_mut().filter(|f| !f.running) {
                        sheet.action = if i == 0 {
                            GitAction::Commit
                        } else {
                            GitAction::CommitPush
                        };
                    }
                },
            ));
        }
        let look = if sheet.running {
            Look::Busy
        } else if sheet.ready() {
            Look::Rest
        } else {
            Look::Disabled
        };
        footer = footer.child(
            parts::Button::new(th.tr(actions::label(sheet.action)))
                .tone(Tone::Primary)
                .keys(Keys::CmdReturn)
                .look(look)
                .build(th)
                .key("git-sheet-run")
                .on_press(State::run_sheet),
        );
    }
    if let Some(error) = &sheet.error {
        form = form.child(
            text::para(th, error.clone(), text::ACTIVITY)
                .color(th.fail)
                .wrap_anywhere(),
        );
    } else if let Some(reason) = &sheet.unwritten {
        let thread = sheet.thread.clone();
        form = form.child(
            row()
                .w_full()
                .center_y()
                .gap(9.)
                .child(
                    text::para(th, reason.clone(), text::TURN_DETAIL)
                        .grow(1.)
                        .shrink()
                        .color(th.ink2)
                        .wrap_anywhere(),
                )
                .child(
                    theme::button(th, "git-text-model", th.tr("Text model"), Tone::Secondary)
                        .on_press(move |s: &mut State| s.open_text_model(&thread)),
                ),
        );
    } else if !sheet.has_selection() && sheet.files.iter().any(|f| f.checked) {
        form = form.child(
            text::para(
                th,
                localized!(
                    th,
                    "Choose up to 1,000 paths. Renames use two paths.",
                    "Elige hasta 1.000 rutas. Cada cambio de nombre usa dos rutas."
                ),
                text::TURN_DETAIL,
            )
            .color(th.ink2),
        );
    }
    form.child(footer)
}
