//! How git actions draw: the bar's control (the pull request's number, the quick action and the
//! menu button), the actions menu, the message sheet, the Pull request tab, Work on a pull
//! request, and the line saying how an action went. Every value comes from the design tokens.

use crate::i18n::Translate;
use ftll_protocol::git::{PrChecks, PrReview, PrState};
use rune::{El, Tx, col, el, row, text_input};

use super::Tab;
use super::actions::{self, Facts};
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
const SHEET_WIDTH: f32 = 560.0;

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
    pub label: &'static str,
    pub ready: bool,
    /// The linked pull request's number and state.
    pub pr: Option<(u64, PrState)>,
    pub compact: bool,
}

impl State {
    /// What the bar's actions control shows, once the thread's checkout is a repository.
    pub fn actions_bar(&self) -> Option<ActionsInfo> {
        let facts = self.action_facts()?;
        let quick = actions::quick(&facts);
        Some(ActionsInfo {
            label: self.tr(quick.label),
            ready: quick.action.is_some(),
            pr: facts.pr.map(|p| (p.number, p.state)),
            compact: false,
        })
    }
}

/// The pull request number's colour: `ok` while it is open, `ink3` once it isn't (DESIGN §11.4).
fn number_ink(th: &Theme, state: PrState) -> rune::Color {
    if state.is_open() { th.ok } else { th.ink3 }
}

/// The bar's control: the pull request's number (opens its tab), the quick action, and the
/// menu button.
pub fn control(th: &Theme, info: &ActionsInfo) -> El {
    let mut out = row().key("git-actions").gap(0.0).center_y();
    if let Some((number, state)) = info.pr.filter(|_| !info.compact) {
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
    // The quick action and its menu are one split pill: the action's words, a hairline, the
    // chevron. Bare words in a bar read as a title, not as a button.
    let h = size::ICON_BUTTON - 2.0;
    let quick = motion::hover(
        row()
            .key("git-quick")
            .role("button")
            .label(info.label)
            .focusable(true)
            .hit()
            .h_full()
            .pl(space::X3)
            .pr(space::X2 + 2.0)
            .center_y(),
        th.hover,
    )
    .child(text::line(th, info.label, text::UI).color(if info.ready { th.ink } else { th.ink3 }))
    .on_press(|s: &mut State| s.git_quick());
    // With little room (the panel docked) only the menu button stays: the bar's title, workspace
    // and state keep the room G1 measured for them, and the menu lists every action.
    if info.compact {
        return out.child(
            parts::icon_button(th, &icon::GIT_PULL_REQUEST, th.tr("Git actions"))
                .key("git-actions-more")
                .on_press(|s: &mut State| s.toggle_actions_menu()),
        );
    }
    let more = motion::hover(
        row()
            .key("git-actions-more")
            .role("button")
            .label(th.tr("Git actions"))
            .focusable(true)
            .hit()
            .h_full()
            .px(space::X1 + 2.0)
            .center()
            .border_sides(glass::LEFT, th.line_strong),
        th.hover,
    )
    .child(icon::small(&icon::CHEVRON_DOWN, th.ink2))
    .on_press(|s: &mut State| s.toggle_actions_menu());
    out.child(
        row()
            .key("git-split")
            .ml(space::X1)
            .h(h)
            .center_y()
            .radius(radius::pill(h))
            .border(1.0, th.line_strong)
            .clip_corners([radius::pill(h); 4])
            .child(quick)
            .child(more),
    )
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
            &MenuAt::Below("git-actions-more".into()),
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

fn entries(s: &State, facts: &Facts) -> Vec<Entry<State>> {
    let mut out = vec![Entry::Heading(s.tr("Git actions").into())];
    let mut why = None;
    for item in actions::items(facts) {
        let action = item.action;
        let key = format!("git-action-{}", item.label.to_lowercase().replace(' ', "-"));
        match item.disabled {
            None => out.push(Entry::item(
                key,
                s.tr(item.label),
                move |s: &mut State, _: &mut Tx| {
                    s.git_act(action);
                },
            )),
            Some(reason) => {
                // A disabled item says what it is, and under it why it waits.
                why.get_or_insert(reason);
                out.push(Entry::Disabled {
                    key,
                    label: s.tr(item.label).into(),
                    why: s.tr(reason).into(),
                });
            }
        }
    }
    let forge = s.thread_forge();
    if let Some(reason) = forge.why() {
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

/// Both push and publish let the user inspect the exact hooks in the request.
pub(crate) fn hook_list(s: &State, th: &Theme, hooks: &ftll_protocol::git::PushHooks) -> El {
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
                .label(name.clone())
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(icon::small(icon, th.ink2))
                .child(text::para(th, name.clone(), text::CODE).color(th.ink).shrink())
                .on_press(move |s: &mut State| s.toggle_hook(request.clone(), index)),
        );
        if let Some((_, _, text)) = preview {
            list = list.child(
                text::para(th, text.clone(), text::CODE)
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
    let list = hook_list(s, th, hooks);
    let (always, toggle) = remember;
    let button = |choice: HookChoice, key: &'static str, tone| {
        let approve = approve.clone();
        parts::Button::new(if choice == HookChoice::Always {
            th.tr("Allow")
        } else {
            th.tr(choice.label())
        })
        .tone(tone)
        .look(if running { Look::Disabled } else { Look::Rest })
        .build(th)
        .key(key)
        .on_press(move |s: &mut State| approve(s, choice))
    };
    col()
        .gap(space::X3)
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "Git runs these hooks when you push to {}. Expand a hook to inspect it.",
                    "Git ejecuta estos hooks al subir cambios a {}. Despliega uno para examinarlo.",
                    hooks.destination
                ),
                text::UI,
            )
            .color(th.ink2),
        )
        .child(list)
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
                .child(theme::button(th, "git-sheet-cancel", th.tr("Cancel"), Tone::Quiet).on_press(cancel))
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
        let title = if sheet.hooks.is_some() {
            th.tr("Run Git hooks for this push?")
        } else {
            th.tr(actions::label(sheet.action))
        };
        let writing = sheet.writing;
        let hint = if writing { th.tr("Writing") } else { "" };
        let mut body = col()
            .key("git-sheet")
            .role("dialog")
            .label(title)
            .w(SHEET_WIDTH)
            .padding(space::X6)
            .gap(space::X3)
            .modal(true, |s: &mut State| s.close_sheet())
            .child(text::para(th, title, text::TITLE).color(th.ink));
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
        if let Some(line) = branch_line(s, sheet.action.opens_pr()) {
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
                .child(section(th, th.tr("Pull request")))
                .child(field(
                    th,
                    "git-pr-title",
                    th.tr("Pull request title"),
                    &sheet.title,
                    if writing { hint } else { th.tr("Title") },
                    None,
                    title_seat,
                ))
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
                                .label(th.tr("Open as a draft"))
                                .on_press(|s: &mut State| s.toggle_pr_draft()),
                        )
                        .child(text::line(th, th.tr("Open as a draft"), text::UI).color(th.ink2)),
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

/// One labelled line of the Pull request tab.
/// One fact of the pull request: its name at the left, the value at the right.
fn fact(th: &Theme, key: &str, name: &str, value: El) -> El {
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
fn facts(th: &Theme, key: &str, rows: Vec<El>) -> El {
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
        PrReview::None => "No decision yet",
    }
}

/// The Pull request tab: the linked one's state, checks, review and watch, or how to link one.
pub fn tab(s: &State, th: &Theme) -> El {
    let language = th.language;
    let mut out = col()
        .key("pr-tab")
        .w_full()
        .grow(1.0)
        .padding(space::X5)
        .gap(space::X2);
    let forge = s.thread_forge();
    let Some(pr) = s.thread_pr() else {
        out = out
            .child(text::line(th, language.tr("No pull request"), text::UI_STRONG).color(th.ink))
            .child(
                text::para(
                    th,
                    forge.why().map(|reason| th.tr(reason)).unwrap_or(
                        language.tr("Link one by its number or URL, or open one from the git actions menu."),
                    ),
                    text::UI,
                )
                .color(th.ink2),
            );
        if forge.ready() {
            out = out.child(
                row()
                    .w_full()
                    .pt(space::X2)
                    .gap(space::X2)
                    .center_y()
                    .child(
                        glass::well(
                            th,
                            row().key("pr-link-well").grow(1.0).h(size::FIELD).center_y(),
                            radius::CONTROL,
                        )
                        .child(
                            text_input(&s.git.actions.link, th.text(text::UI))
                                .key("pr-link-field")
                                .label(language.tr("Pull request number or URL"))
                                .placeholder(language.tr("Number or URL"), th.ink3)
                                .color(th.ink)
                                .w_full()
                                .px(space::X3)
                                .single_line()
                                .on_edit(link_seat)
                                .on_submit(|s: &mut State, _| s.link_pr()),
                        ),
                    )
                    .child(
                        theme::button(th, "pr-link", language.tr("Link"), Tone::Secondary)
                            .on_press(|s: &mut State| s.link_pr()),
                    ),
            );
            if let Some(error) = &s.git.actions.link_error {
                out = out.child(
                    text::para(th, error.clone(), text::UI)
                        .key("pr-link-error")
                        .color(th.fail),
                );
            }
            out = out.child(
                row().pt(space::X3).child(
                    theme::button(th, "pr-work", language.tr("Work on a pull request"), Tone::Quiet)
                        .on_press(|s: &mut State| s.open_work_on_pr()),
                ),
            );
        }
        return out;
    };
    let (mark, checks) = checks_of(pr.checks);
    let watch = pr.watch;
    let url = pr.url.clone();
    let ink = number_ink(th, pr.state);
    // The head: what it is in the transcript's voice, then its number, state and branches.
    out = out.gap(space::X4).child(
        col()
            .key("pr-head")
            .w_full()
            .gap(space::X1)
            .child(text::para(th, pr.title.clone(), text::READ_STRONG).color(th.ink))
            .child(
                row()
                    .w_full()
                    .gap(space::X1)
                    .center_y()
                    .child(icon::small(&icon::GIT_PULL_REQUEST, ink).mr(2.0))
                    .child(text::line(th, format!("#{}", pr.number), text::FIGURE).color(ink))
                    .child(
                        text::line(
                            th,
                            format!("· {}", th.tr(actions::state_text(pr.state))),
                            text::FIGURE,
                        )
                        .key("pr-state")
                        .color(th.ink3),
                    )
                    .children((!pr.head.is_empty()).then(|| {
                        text::clipped(th, format!("· {} → {}", pr.head, pr.base), text::FIGURE)
                            .key("pr-branch")
                            .color(th.ink3)
                            .shrink()
                    })),
            ),
    );
    out = out
        .child(facts(
            th,
            "pr-facts",
            vec![
                fact(
                    th,
                    "pr-checks",
                    language.tr("Checks"),
                    row()
                        .gap(space::X2)
                        .center_y()
                        .child(parts::mark(th, mark))
                        .child(text::line(th, th.tr(checks), text::UI).color(
                            if pr.checks == PrChecks::Failing {
                                th.fail
                            } else {
                                th.ink
                            },
                        )),
                ),
                fact(
                    th,
                    "pr-review",
                    language.tr("Review"),
                    text::line(th, th.tr(review_of(pr.review)), text::UI).color(th.ink),
                ),
            ],
        ))
        .child(facts(
            th,
            "pr-watch-card",
            vec![
                row()
                    .key("pr-watch-row")
                    .w_full()
                    .px(space::X3)
                    .py(space::X3)
                    .gap(space::X3)
                    .center_y()
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(2.0)
                            .child(text::line(th, language.tr("Watch for the agent"), text::UI).color(th.ink))
                            .child(
                                text::para(
                                    th,
                                    language.tr("Failing checks and new comments reach the agent."),
                                    text::FIGURE,
                                )
                                .color(th.ink3),
                            ),
                    )
                    .child(
                        parts::switch(th, "pr-watch", watch)
                            .label(language.tr("Watch for the agent"))
                            .on_press(|s: &mut State| s.toggle_pr_watch()),
                    ),
            ],
        ))
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(
                    theme::button(th, "pr-open", language.tr("Open in browser"), Tone::Secondary)
                        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                            if tx.open_url(&url).is_err() {
                                tx.copy(url.clone());
                                s.transcript.toast =
                                    Some(localized!(language, "Copied {url}", "Se copió {url}"));
                            }
                        }),
                )
                .child(
                    theme::button(th, "pr-refresh", language.tr("Refresh"), Tone::Quiet)
                        .on_press(|s: &mut State| s.refresh_pr()),
                )
                .child(el().grow(1.0))
                .child(
                    theme::button(th, "pr-unlink", language.tr("Unlink"), Tone::Quiet)
                        .on_press(|s: &mut State| s.unlink_pr()),
                ),
        )
        // Pull requests (N3): every pull request of the project, to review and merge.
        .child(
            theme::button(th, "pr-all", language.tr("All pull requests"), Tone::Quiet).on_press(
                |s: &mut State| {
                    if let Some(project) = s.selected_project() {
                        s.open_pulls(project);
                    }
                },
            ),
        );
    out
}
