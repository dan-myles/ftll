//! The device worker reads one chosen folder. Only the reviewed conversation can be sent.

use super::{Preview, Target};
use crate::State;
use crate::i18n::Translate;
use crate::organize::sheet::{actions, labelled, sheet};
use crate::theme::{
    self, Theme, icon, motion,
    parts::{self, Keys, Tone},
    text,
};
use ftll_client::session_file::{Batch, Session, Sessions, TryRecvError};
use ftll_design::theme::brand;
use ftll_protocol::{Project, RequestId, transcript::Role};
use rune::{El, FileDialogOptions, Key, KeyEvent, TextEdit, Tx, col, row, text_input};

#[derive(Debug, Copy, Clone, PartialEq)]
enum Menu {
    Source,
    Project,
}

#[derive(Debug)]
pub(super) struct Picker {
    pub(super) target: Target,
    request: RequestId,
    pending: Option<Sessions>,
    menu: Option<Menu>,
    query: TextEdit,
    source: Option<&'static str>,
    selected: usize,
    rows: Vec<Export>,
    note: Option<String>,
}

#[derive(Debug)]
struct Export {
    title: String,
    session: Session,
}

impl Picker {
    pub(super) fn new(target: Target) -> Self {
        Self {
            target,
            request: ftll_client::new_request_id(),
            pending: None,
            menu: None,
            query: TextEdit::default(),
            source: None,
            selected: 0,
            rows: Vec::new(),
            note: None,
        }
    }

    fn loaded(&mut self, language: theme::Language, batch: Batch) {
        self.selected = 0;
        self.query = TextEdit::default();
        self.source = batch.sessions.first().map(|s| s.conversation.agent);
        self.note = if batch.partial {
            Some(localized!(
                language,
                "Some files were skipped. Choose a smaller folder or a single file.",
                "Se omitieron archivos. Elige una carpeta más pequeña o un solo archivo."
            ))
        } else if batch.sessions.is_empty() {
            Some(localized!(
                language,
                "No session exports found in this folder.",
                "No se encontraron sesiones en esta carpeta."
            ))
        } else {
            None
        };
        self.rows = batch
            .sessions
            .into_iter()
            .map(|session| {
                let conversation = &session.conversation;
                let title = conversation
                    .messages
                    .iter()
                    .find(|m| m.role == Role::User)
                    .and_then(|m| m.text.trim().lines().next())
                    .unwrap_or(&conversation.path)
                    .chars()
                    .take(160)
                    .collect();
                Export { title, session }
            })
            .collect();
    }

    fn matches(&self) -> Vec<usize> {
        let query = self.query.text.trim().to_lowercase();
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(i, export)| {
                let c = &export.session.conversation;
                (self.source == Some(c.agent)
                    && (query.is_empty()
                        || export.title.to_lowercase().contains(&query)
                        || c.path.to_lowercase().contains(&query)))
                .then_some(i)
            })
            .collect()
    }

    fn choice(&self, visible: &[usize]) -> Option<usize> {
        if visible.contains(&self.selected) {
            Some(self.selected)
        } else {
            visible.first().copied()
        }
    }
}

impl State {
    fn start_export_dialog(&mut self) -> Option<RequestId> {
        let picker = self.organize.import.picker.as_mut()?;
        picker.menu = None;
        let request = ftll_client::new_request_id();
        picker.request = request.clone();
        Some(request)
    }

    fn pick_one_file(&mut self, tx: &mut Tx) {
        let language = self.language();
        let Some(id) = self.start_export_dialog() else {
            return;
        };
        tx.open_file(
            FileDialogOptions {
                title: self
                    .tr("Choose a Claude Code, Codex, Pi or ACP session file")
                    .into(),
                ..Default::default()
            },
            move |s: &mut State, picked, _| {
                let Some(picker) = &s.organize.import.picker else {
                    return;
                };
                if picker.request != id || !picker.target.current(s) {
                    return;
                }
                let result = match (picked, &s.device) {
                    (Ok(Some(path)), Some(device)) => device.session_file(id.clone(), path),
                    (Ok(None), _) => return,
                    (Err(error), _) => Err(localized!(
                        language,
                        "Could not choose a session file. {error}",
                        "No se pudo elegir un archivo de sesión. {error}"
                    )),
                    (_, None) => Err(language.tr("The file reader isn't available.").into()),
                };
                match result {
                    Ok(()) => {
                        if let Some(picker) = s.organize.import.picker.take() {
                            s.organize.import.reading = Some((id.clone(), picker.target));
                        }
                    }
                    Err(error) => {
                        if let Some(picker) = &mut s.organize.import.picker {
                            picker.note = Some(error);
                        }
                    }
                }
            },
        );
    }

    fn choose_exports(&mut self, tx: &mut Tx) {
        let language = self.language();
        let Some(request) = self.start_export_dialog() else {
            return;
        };
        tx.open_folder(
            FileDialogOptions {
                title: localized!(
                    language,
                    "Choose a folder of session exports",
                    "Elige una carpeta de sesiones exportadas"
                ),
                ..Default::default()
            },
            move |s: &mut State, picked, tx| {
                let Some(picker) = &s.organize.import.picker else {
                    return;
                };
                if request != picker.request || !picker.target.current(s) {
                    return;
                }
                let result = match (picked, &s.device) {
                    (Ok(None), _) => return,
                    (Ok(Some(path)), Some(device)) => device.sessions(path),
                    (Err(e), _) => Err(localized!(
                        language,
                        "Could not choose a folder. {e}",
                        "No se pudo elegir una carpeta. {e}"
                    )),
                    (_, None) => Err(language.tr("The file reader isn't available.").into()),
                };
                let Some(picker) = &mut s.organize.import.picker else {
                    return;
                };
                picker.rows.clear();
                picker.source = None;
                picker.note = None;
                match result {
                    Ok(receiver) => {
                        picker.pending = Some(receiver);
                        tx.wake_after(std::time::Duration::ZERO);
                    }
                    Err(why) => picker.note = Some(why),
                }
            },
        );
    }

    fn review_export(&mut self) {
        let Some(picker) = &self.organize.import.picker else {
            return;
        };
        if picker.menu.is_some() || picker.pending.is_some() || !picker.target.current(self) {
            return;
        }
        let Some(i) = picker.choice(&picker.matches()) else {
            return;
        };
        if let Some(mut picker) = self.organize.import.picker.take() {
            let conversation = picker.rows.swap_remove(i).session.conversation;
            self.organize.import.preview = Some(Preview::new(self.language(), picker.target, conversation));
        }
    }
}

pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let import = &s.organize.import;
    let target = if let Some(picker) = &import.picker {
        &picker.target
    } else if let Some((_, target)) = &import.reading {
        target
    } else if let Some(preview) = &import.preview {
        &preview.target
    } else {
        return false;
    };
    if !target.current(s) {
        s.organize.import.cancel();
        return true;
    }
    let language = s.language();
    let Some(picker) = &mut s.organize.import.picker else {
        return false;
    };
    let Some(rx) = &mut picker.pending else {
        return false;
    };
    match rx.try_recv() {
        Err(TryRecvError::Empty) => {
            tx.wake_after(std::time::Duration::from_millis(40));
            return false;
        }
        Err(TryRecvError::Closed) => {
            picker.note = Some(language.tr("The file reader isn't available.").into())
        }
        Ok(Err(why)) => picker.note = Some(why),
        Ok(Ok(batch)) => {
            picker.loaded(language, batch);
            if !picker.rows.is_empty() {
                tx.focus("sessions-search", true);
            }
        }
    }
    picker.pending = None;
    true
}

pub(crate) fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(picker) = &mut s.organize.import.picker else {
        return false;
    };
    match key.key {
        Key::Escape if picker.menu.is_some() => picker.menu = None,
        Key::Escape => s.close_organize(),
        Key::Command('f') if key.mods.cmd && !picker.rows.is_empty() => {
            picker.menu = None;
            tx.focus("sessions-search", true);
        }
        Key::Enter => s.review_export(),
        Key::Up | Key::Down if picker.menu.is_none() => {
            let matches = picker.matches();
            if matches.is_empty() {
                return true;
            }
            let at = matches.iter().position(|i| *i == picker.selected).unwrap_or(0);
            let next = if key.key == Key::Up {
                at.saturating_sub(1)
            } else {
                (at + 1).min(matches.len() - 1)
            };
            picker.selected = matches[next];
        }
        _ => return false,
    }
    true
}

fn project_name(s: &State, p: &Project) -> String {
    let name = &p.name;
    match p.checkouts.as_slice() {
        [only] => {
            let machine = crate::machines::name_of(s, &only.machine);
            localized!(s, "{name} on {machine}", "{name} en {machine}")
        }
        _ => name.clone(),
    }
}

fn selector(th: &Theme, key: &'static str, label: &str, value: String, menu: Menu, open: bool) -> El {
    let p = brand::palette(th);
    let button = row()
        .key(key)
        .role("button")
        .focusable(true)
        .hit()
        .label(format!("{label}, {value}"))
        .expanded(open)
        .w_full()
        .min_h(44.)
        .center_y()
        .px(14.)
        .py(11.)
        .gap(12.)
        .radius(7.)
        .fill(p.well)
        .border(1., p.input)
        .child(
            text::clipped(th, value, brand::geist(14., 400., 22.))
                .grow(1.)
                .shrink()
                .min_w(0.)
                .color(p.foreground),
        )
        .child(icon::small(&icon::CHEVRON_DOWN, p.muted_foreground))
        .on_press(move |s: &mut State| {
            if let Some(picker) = &mut s.organize.import.picker {
                picker.menu = (picker.menu != Some(menu)).then_some(menu);
            }
        });
    labelled(th, label, button)
}

fn choices(s: &State, th: &Theme, picker: &Picker, menu: Menu) -> El {
    let mut choices = col()
        .w_full()
        .key("sessions-choices")
        .max_h(180.)
        .scroll(Default::default());
    match menu {
        Menu::Source => {
            for source in ["Claude Code", "Codex", "Pi", "ACP", "Mixed"] {
                if !picker.rows.iter().any(|r| r.session.conversation.agent == source) {
                    continue;
                }
                choices = choices.child(
                    theme::button(th, &format!("sessions-source-{source}"), source, Tone::Quiet).on_press(
                        move |s: &mut State| {
                            if let Some(picker) = &mut s.organize.import.picker {
                                picker.source = Some(source);
                                picker.menu = None;
                                picker.selected = 0;
                            }
                        },
                    ),
                );
            }
            choices = choices.child(choose(th));
        }
        Menu::Project => {
            for project in s
                .store
                .shell
                .projects
                .iter()
                .filter(|p| !p.sidebar.archived && !p.sidebar.scratch && p.git != Some(false))
            {
                let id = project.id.clone();
                choices = choices.child(
                    theme::button(
                        th,
                        &format!("sessions-project-{id}"),
                        &project_name(s, project),
                        Tone::Quiet,
                    )
                    .on_press(move |s: &mut State| {
                        if let Some(picker) = &mut s.organize.import.picker {
                            picker.target.project = id.clone();
                            picker.menu = None;
                        }
                    }),
                );
            }
        }
    }
    choices
}

fn choose(th: &Theme) -> El {
    row()
        .center_y()
        .gap(12.)
        .child(
            theme::button(
                th,
                "sessions-folder",
                &localized!(th, "Choose folder", "Elegir carpeta"),
                Tone::Secondary,
            )
            .on_press_tx(State::choose_exports),
        )
        .child(
            theme::button(
                th,
                "sessions-file",
                &localized!(th, "Choose file", "Elegir archivo"),
                Tone::Quiet,
            )
            .on_press_tx(State::pick_one_file),
        )
}

fn detail(s: &State, session: &Session) -> String {
    let n = session.conversation.messages.len();
    let count = if n == 1 {
        localized!(s, "1 message", "1 mensaje")
    } else {
        localized!(s, "{n} messages", "{n} mensajes")
    };
    let Some(zone) = &s.organize.zone else {
        return count;
    };
    let date = |ms| {
        jiff::Timestamp::from_millisecond(ms)
            .ok()
            .map(|t| t.to_zoned(zone.clone()).date())
    };
    let Some(day) = session.modified.and_then(date) else {
        return count;
    };
    let now = date(s.organize_now());
    let label = if Some(day) == now {
        s.tr("Today").to_owned()
    } else if s.language() == theme::Language::Spanish {
        day.strftime("%d/%m/%Y").to_string()
    } else if now.is_some_and(|d| d.year() == day.year()) {
        day.strftime("%b %-d").to_string()
    } else {
        day.strftime("%b %-d, %Y").to_string()
    };
    format!("{label} · {count}")
}

fn results(s: &State, th: &Theme, picker: &Picker, matches: &[usize], selected: Option<usize>) -> El {
    let p = brand::palette(th);
    let mut list = col()
        .key("sessions-list")
        .w_full()
        .max_h(192.)
        .scroll(Default::default())
        .reveal_selected(true);
    for &i in matches {
        let export = &picker.rows[i];
        let active = Some(i) == selected;
        let meta = detail(s, &export.session);
        let row = row()
            .key(format!("session-{i}"))
            .w_full()
            .center_y()
            .role("button")
            .label(format!("{}, {meta}", export.title))
            .focusable(true)
            .a11y_selected(active)
            .focus_selected(active)
            .hit()
            .px(12.)
            .py(10.)
            .gap(12.)
            .radius(6.)
            .child(icon::icon(&icon::FILE_TEXT, p.foreground))
            .child(
                col()
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .gap(1.)
                    .child(text::clipped(th, &export.title, brand::geist(15., 480., 23.)).color(p.foreground))
                    .child(text::line(th, meta, brand::geist(13., 400., 20.)).color(p.muted_foreground)),
            )
            .on_press(move |s: &mut State| {
                if let Some(picker) = &mut s.organize.import.picker {
                    picker.selected = i;
                }
            });
        list = list.child(if active {
            row.fill(p.input)
        } else {
            motion::hover(row, p.input)
        });
    }
    if matches.is_empty() {
        list = list.child(
            text::para(th, th.tr("No matches"), text::UI)
                .key("sessions-none")
                .color(p.muted_foreground),
        );
    }
    list
}

pub(super) fn dialog(s: &State, th: &Theme, picker: &Picker) -> El {
    let p = brand::palette(th);
    let title = localized!(th, "Import a conversation", "Importar una conversación");
    let mut body = sheet(th, "import-sessions", &title);
    let source = localized!(th, "Source", "Origen");
    if let Some(agent) = picker.source {
        body = body.child(selector(
            th,
            "sessions-source",
            &source,
            agent.to_owned(),
            Menu::Source,
            picker.menu == Some(Menu::Source),
        ));
    } else if picker.pending.is_some() {
        body = body.child(
            text::para(
                th,
                localized!(th, "Reading local sessions…", "Leyendo sesiones locales…"),
                text::UI,
            )
            .key("sessions-loading")
            .color(p.muted_foreground),
        );
    } else {
        let hint = localized!(
            th,
            "Choose a Claude Code, Codex, Pi or ACP export. You can review it before importing.",
            "Elige una exportación de Claude Code, Codex, Pi o ACP. Podrás revisarla antes de importarla."
        );
        body = body.child(labelled(
            th,
            &source,
            col()
                .gap(12.)
                .child(text::para(th, hint, text::UI).color(p.muted_foreground))
                .child(choose(th)),
        ));
    }
    if let Some(project) = s
        .store
        .shell
        .projects
        .iter()
        .find(|p| p.id == picker.target.project)
    {
        body = body.child(selector(
            th,
            "sessions-project",
            th.tr("Project"),
            project_name(s, project),
            Menu::Project,
            picker.menu == Some(Menu::Project),
        ));
    }
    let matches = picker.matches();
    let selected = picker.choice(&matches);
    if let Some(menu) = picker.menu {
        body = body.child(choices(s, th, picker, menu));
    } else if !picker.rows.is_empty() {
        let search = localized!(th, "Search local sessions", "Buscar sesiones locales");
        let input = text_input(&picker.query, th.text(brand::geist(15., 400., 23.)))
            .key("sessions-search")
            .single_line()
            .label(search.clone())
            .placeholder(search, p.muted_foreground)
            .color(p.foreground)
            .grow(1.)
            .shrink()
            .min_w(0.)
            .on_edit(|s: &mut State| match &mut s.organize.import.picker {
                Some(picker) => &mut picker.query,
                None => &mut s.git.scratch,
            })
            .on_input_key(on_key);
        body = body
            .child(
                row()
                    .w_full()
                    .h(46.)
                    .center_y()
                    .gap(12.)
                    .px(14.)
                    .fill(p.well)
                    .border(1., p.input)
                    .radius(7.)
                    .child(icon::icon(&icon::SEARCH, p.muted_foreground))
                    .child(input)
                    .child(text::line(th, "⌘ F", brand::mono(12., 400., 18.)).color(p.muted_foreground)),
            )
            .child(results(s, th, picker, &matches, selected));
    }
    if let Some(note) = &picker.note {
        body = body.child(
            text::para(th, note, text::UI)
                .key("sessions-note")
                .color(p.muted_foreground),
        );
    }
    let ready = selected.is_some() && picker.menu.is_none() && picker.target.current(s);
    let review = parts::Button::new(th.tr("Import conversation"))
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(if ready {
            parts::Look::Rest
        } else {
            parts::Look::Disabled
        })
        .build(th)
        .key("sessions-review")
        .disabled(!ready)
        .on_press(State::review_export);
    body.child(
        actions(th)
            .child(
                theme::button(th, "sessions-cancel", th.tr("Cancel"), Tone::Quiet)
                    .on_press(State::close_organize),
            )
            .child(review),
    )
}

pub(crate) fn choose_scene(s: &mut State) {
    crate::composer::scenes::idle(s);
    crate::organize::scenes::pin_clock(s);
    let project = ftll_protocol::ProjectId::from("p-ftll");
    if let Some(p) = s.store.shell.projects.iter_mut().find(|p| p.id == project) {
        p.checkouts = vec![ftll_protocol::placement::Checkout {
            machine: "stapler".into(),
            path: p.path.clone(),
        }];
    }
    s.pick_conversation(project);
}

pub(crate) fn empty_scene(s: &mut State) {
    choose_scene(s);
    let language = s.language();
    if let Some(picker) = &mut s.organize.import.picker {
        picker.loaded(language, Batch::default());
    }
}

pub(crate) fn scene(s: &mut State) {
    choose_scene(s);
    let session = |title: &str, days| {
        let mut conversation = super::example();
        conversation.messages[0].text = title.into();
        Session {
            conversation,
            modified: Some(crate::organize::scenes::NOW - days * 86_400_000i64),
        }
    };
    let language = s.language();
    if let Some(picker) = &mut s.organize.import.picker {
        picker.loaded(
            language,
            Batch {
                sessions: vec![
                    session("Port the diff view", 0i64),
                    session("Investigate relay retries", 2i64),
                ],
                partial: false,
            },
        );
    }
}
