//! Pick a local export, review just its conversation, and confirm the target project
//! before any of the file's contents leave this device.

use crate::State;
use crate::i18n::Translate;
use crate::theme::{
    self, Theme, motion,
    parts::{self, Tone},
    radius, size, space, text,
};
use ftll_client::{Update, session_file::Conversation};
use ftll_protocol::{Command, LogId, ProjectId, Reply, RequestId, ThreadId, transcript::Role};
use rune::{El, FileDialogOptions, Tx, col, row};

mod picker;
pub(crate) use picker::{on_key, poll, scene as picker_scene};

#[derive(Debug, Default)]
pub struct Import {
    picker: Option<picker::Picker>,
    reading: Option<(RequestId, Target)>,
    pub(super) preview: Option<Preview>,
    sending: Option<(RequestId, Target, Option<String>)>,
}

impl Import {
    pub(super) fn picking(&self) -> bool {
        self.picker.is_some()
    }

    pub(super) fn cancel(&mut self) {
        self.picker = None;
        self.reading = None;
        self.preview = None;
    }
}

#[derive(Debug)]
struct Target {
    project: ProjectId,
    log: Option<LogId>,
    selected: Option<ThreadId>,
    draft: u64,
}

impl Target {
    fn new(s: &State, project: ProjectId) -> Self {
        Self {
            project,
            log: s.store.log.clone(),
            selected: s.selected.clone(),
            draft: s.composer.generation,
        }
    }

    fn current(&self, s: &State) -> bool {
        self.log == s.store.log
            && self.selected == s.selected
            && self.draft == s.composer.generation
            && s.store
                .shell
                .projects
                .iter()
                .any(|p| p.id == self.project && !p.sidebar.archived)
    }
}

#[derive(Debug)]
pub(super) struct Preview {
    target: Target,
    conversation: Conversation,
    history: String,
    source: String,
    pages: Vec<std::ops::Range<usize>>,
    page: usize,
    attach: bool,
}

const PAGE_CHARS: usize = 1800;
const SEPARATOR: &str = "\n\n";

/// Pack whole messages into each page. Only an oversized message needs a
/// word break, or a character boundary for a long unbroken token.
fn preview_pages(messages: &[String]) -> Vec<std::ops::Range<usize>> {
    let mut pages = Vec::new();
    let mut page = 0..0;
    let mut used = 0;
    for message in messages {
        let mut text = message.as_str();
        let mut count = text.chars().count();
        if used > 0 {
            let start = page.end + SEPARATOR.len();
            if used + SEPARATOR.len() + count > PAGE_CHARS {
                pages.push(page);
                page = start..start;
                used = 0;
            } else {
                used += SEPARATOR.len();
                page.end = start;
            }
        }
        while count > PAGE_CHARS {
            // Avoid a page with just a speaker label before a long token.
            let mut chars = text.char_indices();
            let mut split = None;
            for (i, (at, ch)) in chars.by_ref().take(PAGE_CHARS).enumerate() {
                if i >= PAGE_CHARS / 2 && ch.is_whitespace() {
                    split = Some((at + ch.len_utf8(), i + 1));
                }
            }
            let (split, consumed) = split.unwrap_or((chars.offset(), PAGE_CHARS));
            let end = page.end + split;
            pages.push(page.start..end);
            page = end..end;
            count -= consumed;
            text = &text[split..];
        }
        page.end += text.len();
        used += count;
    }
    pages.push(page);
    pages
}

impl Preview {
    fn new(language: crate::theme::Language, target: Target, conversation: Conversation) -> Self {
        let path = &conversation.path;
        let shown = if path.chars().count() > 48 {
            let start = path.chars().take(20).collect::<String>();
            let tail = path.char_indices().rev().nth(23).map_or(0, |(at, _)| at);
            format!("{start}…{}", &path[tail..])
        } else {
            path.clone()
        };
        let count = conversation.messages.len();
        let suffix = if count == 1 { "message" } else { "messages" };
        let suffix = language.tr(suffix);
        let source = localized!(
            language,
            "{} session · {shown} · {count} {suffix}",
            "Sesión de {} · {shown} · {count} {suffix}",
            conversation.agent
        );
        let messages = conversation
            .messages
            .iter()
            .map(|m| {
                let who = match m.role {
                    Role::User => language.tr("User"),
                    Role::Assistant => language.tr("Assistant"),
                };
                format!("{who}\n{}", m.text)
            })
            .collect::<Vec<_>>();
        let history = messages.join(SEPARATOR);
        // A frame only lays out the current page, including on large imports.
        let pages = preview_pages(&messages);
        Self {
            target,
            source,
            conversation,
            history,
            pages,
            page: 0,
            attach: false,
        }
    }
}

impl State {
    pub(crate) fn pick_conversation(&mut self, project: ProjectId) {
        let language = self.keys.remembered.language;
        self.sidebar.menu = None;
        if self.organize.import.sending.is_some() {
            self.notice = Some(language.tr("Wait for the current import to finish.").into());
            return;
        }
        self.organize_zone();
        self.organize.import.cancel();
        self.organize.import.picker = Some(picker::Picker::new(Target::new(self, project)));
    }

    fn pick_one_file(&mut self, tx: &mut Tx) {
        let language = self.language();
        let Some(picker) = self.organize.import.picker.take() else {
            return;
        };
        let target = picker.target;
        if !target.current(self) {
            return;
        }
        let id = ftll_client::new_request_id();
        self.organize.import.reading = Some((id.clone(), target));
        tx.open_file(
            FileDialogOptions {
                title: self
                    .tr("Choose a Claude Code, Codex, Pi or ACP session file")
                    .into(),
                ..Default::default()
            },
            move |s: &mut State, picked, _| {
                if !s
                    .organize
                    .import
                    .reading
                    .as_ref()
                    .is_some_and(|(r, t)| r == &id && t.current(s))
                {
                    return;
                }
                let result = match (picked, &s.device) {
                    (Ok(Some(path)), Some(device)) => device.session_file(id.clone(), path),
                    (Ok(None), _) => {
                        s.organize.import.reading = None;
                        return;
                    }
                    (Err(error), _) => Err(localized!(
                        language,
                        "Could not choose a session file. {error}",
                        "No se pudo elegir un archivo de sesión. {error}"
                    )),
                    (_, None) => Err(language.tr("The file reader isn't available.").into()),
                };
                if let Err(error) = result {
                    s.organize.import.reading = None;
                    s.notice = Some(error);
                }
            },
        );
    }

    pub(crate) fn session_file_read(&mut self, request: &RequestId, result: Result<Conversation, String>) {
        let Some((_, target)) = self.organize.import.reading.take_if(|(id, _)| id == request) else {
            return;
        };
        if !target.current(self) || self.organize.dialog() {
            return;
        }
        match result {
            Ok(conversation) => {
                self.organize.import.preview = Some(Preview::new(self.language(), target, conversation))
            }
            Err(why) => self.notice = Some(why),
        }
    }

    fn submit_import(&mut self) {
        let Some(preview) = self.organize.import.preview.take() else {
            return;
        };
        if !preview.target.current(self) || self.organize.import.sending.is_some() {
            return;
        }
        let command = Command::ThreadImport {
            repositories: None,
            project: preview.target.project.clone(),
            model: None,
            messages: preview.conversation.messages,
        };
        if let Some(id) = self.send(command) {
            self.organize.import.sending =
                Some((id, preview.target, preview.attach.then_some(preview.history)));
        }
    }

    pub(crate) fn import_update(&mut self, update: &Update) {
        let request = match update {
            Update::Failed { request, .. } | Update::Replied { request, .. } => request,
            _ => return,
        };
        let Some((_, target, history)) = self.organize.import.sending.take_if(|(r, ..)| r == request) else {
            return;
        };
        let Update::Replied {
            reply: Reply::Thread { thread },
            ..
        } = update
        else {
            return;
        };
        if thread.project != target.project || !target.current(self) {
            return;
        }
        // Never replace a draft. The imported thread is also available in the sidebar.
        if self.has_unsent_draft() {
            self.notice = Some(
                self.tr("Imported the conversation. Open it from the sidebar when you're ready.")
                    .into(),
            );
            return;
        }
        self.open_thread(thread.id.clone());
        if let Some(text) = history {
            let id = self.composer.next_id();
            self.composer.attachments.push(crate::composer::Pending::bytes(
                id,
                "conversation.txt".into(),
                "text/plain".into(),
                text,
            ));
        }
    }

    fn turn_preview_page(&mut self, step: isize) {
        if let Some(p) = &mut self.organize.import.preview {
            p.page = p.page.saturating_add_signed(step).min(p.pages.len() - 1);
        }
    }
}

pub(super) fn dialog(s: &State, th: &Theme) -> Option<El> {
    if let Some(picker) = &s.organize.import.picker {
        return Some(picker::dialog(s, th, picker));
    }
    let preview = s.organize.import.preview.as_ref()?;
    let name = s
        .store
        .shell
        .projects
        .iter()
        .find(|p| p.id == preview.target.project)
        .map_or(th.tr("project"), |p| p.name.as_str());
    let page = preview.page;
    let words = preview.history[preview.pages[page].clone()].to_owned();
    let pages = preview.pages.len();
    let navigation = (pages > 1).then(|| {
        let turn = |key: &str, label: &str, step, disabled| {
            use theme::parts::{Button, Look};
            Button::new(label)
                .tone(Tone::Quiet)
                .look(if disabled { Look::Disabled } else { Look::Rest })
                .build(th)
                .key(key)
                .on_press(move |s: &mut State| s.turn_preview_page(step))
        };
        // Tabular digits keep both controls fixed even when going from 9 to 10.
        let width = rune::text::measure(
            &localized!(th, "{pages} of {pages}", "{pages} de {pages}"),
            &[],
            th.text(text::FIGURE),
            None,
        )
        .0;
        row()
            .gap(space::X2)
            .center_y()
            .child(turn("import-prev", th.tr("Previous"), -1, page == 0))
            .child(
                text::line(
                    th,
                    localized!(th, "{} of {pages}", "{} de {pages}", page + 1),
                    text::FIGURE,
                )
                .min_w(width)
                .color(th.ink2),
            )
            .child(turn("import-next", th.tr("Next"), 1, page + 1 >= pages))
    });
    // Keep the well at full contrast even on a quick reversal.
    let file = col()
        .key("session-preview")
        .h(size::MENU)
        .w_full()
        .fill(th.well)
        .radius(radius::CONTROL)
        .px(space::X3)
        .py(space::X3)
        .child(motion::words(
            th,
            col()
                .key(format!("session-preview-{page}"))
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .scroll(Default::default())
                .child(text::para(th, words, text::UI).color(th.ink)),
        ));
    let busy = s.has_unsent_draft();
    let hint = if busy {
        th.tr("Your current draft will stay open. Finish it before importing if you want to attach this conversation.")
    } else {
        th.tr("The agent starts fresh. It sees the imported text only if you send the attachment.")
    };
    let switch = theme::parts::switch(th, "import-attach", preview.attach && !busy)
        .disabled(busy)
        .label(th.tr("Attach to first draft"))
        .checked(preview.attach && !busy)
        .on_press(|s: &mut State| {
            if let Some(p) = &mut s.organize.import.preview {
                p.attach = !p.attach;
            }
        });
    let attach = col()
        .w_full()
        .gap(space::X1)
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(
                    text::line(th, th.tr("Attach to first draft"), text::UI_STRONG)
                        .color(th.ink)
                        .grow(1.0),
                )
                .child(switch),
        )
        .child(text::para(th, hint, text::UI).color(th.ink2));
    let buttons = parts::sheet_actions(th)
        .child(
            theme::button(th, "import-cancel", th.tr("Cancel"), Tone::Quiet).on_press(State::close_organize),
        )
        .child(
            theme::button(th, "import-save", th.tr("Import"), Tone::Primary)
                .disabled(!preview.target.current(s))
                .on_press(State::submit_import),
        );
    Some(
        col()
            .key("import-conversation")
            .role("dialog")
            .label(th.tr("Import conversation"))
            .w(size::DIALOG)
            .gap(space::X3)
            .child(
                text::clipped(
                    th,
                    localized!(
                        th,
                        "Import conversation into {name}",
                        "Importar conversación en {name}"
                    ),
                    text::TITLE,
                )
                .color(th.ink),
            )
            .child(text::para(th, preview.source.clone(), text::UI).color(th.ink2))
            .children(preview.conversation.shortened.then(|| {
                text::para(
                    th,
                    th.tr("Only the most recent messages fit. Earlier messages will be left out."),
                    text::UI,
                )
                .color(th.ink2)
            }))
            .child(file)
            .children(navigation)
            .child(attach)
            .child(buttons),
    )
}

fn example() -> Conversation {
    use ftll_protocol::transcript::Message;
    Conversation {
        agent: "Claude Code",
        path: "~/.claude/projects/ftll/abc.jsonl".into(),
        shortened: false,
        messages: vec![
            Message {
                role: Role::User,
                text: "What survives a disconnect?".into(),
            },
            Message {
                role: Role::Assistant,
                text: "The event log keeps every completed write. When the window reconnects it requests the events after its last cursor.".into(),
            },
            Message {
                role: Role::User,
                text: "Let's add a test for two disconnects in a row.".into(),
            },
        ],
    }
}

pub fn scene(s: &mut State) {
    crate::composer::scenes::idle(s);
    let target = Target::new(s, "p-ftll".into());
    s.organize.import.preview = Some(Preview::new(s.language(), target, example()));
}

pub(super) fn example_read(s: &mut State) -> ftll_client::DeviceEvent {
    crate::composer::scenes::idle(s);
    let request = RequestId::from("session-file");
    s.organize.import.reading = Some((request.clone(), Target::new(s, "p-ftll".into())));
    let mut conversation = example();
    for i in 1..=24 {
        conversation.messages.push(ftll_protocol::transcript::Message {
            role: Role::Assistant,
            text: format!("Run {i} resumed at the last saved cursor. Both clients saw the reply once."),
        });
    }
    ftll_client::DeviceEvent::SessionFile {
        request,
        result: Ok(conversation),
    }
}

/// A local read, a second page and a quick turn back before it settles.
pub fn pages(s: &mut State) {
    use crate::motion::{Feed, Step};
    let read = example_read(s);
    s.motion.play(Feed::new(vec![
        (0.3, Step::Device(Box::new(read))),
        (0.95, Step::Act(|s| s.turn_preview_page(1))),
        (1.08, Step::Act(|s| s.turn_preview_page(-1))),
        (1.65, Step::Act(State::close_organize)),
    ]));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_messages_keep_every_character_on_bounded_pages() {
        let messages = [
            "Usuario\n¿Listo?".to_owned(),
            format!(
                "Asistente\n{}{}",
                "última línea ".repeat(200),
                "界".repeat(PAGE_CHARS * 2)
            ),
            "Usuario\nGracias".to_owned(),
        ];
        let history = messages.join(SEPARATOR);
        let pages = preview_pages(&messages);
        let slices: Vec<_> = pages.iter().map(|range| &history[range.clone()]).collect();
        assert_eq!(slices[0], messages[0]);
        assert!(slices[1].ends_with(' '));
        assert!(
            slices
                .iter()
                .all(|s| !s.is_empty() && s.chars().count() <= PAGE_CHARS)
        );
        assert_eq!(slices[1..].concat(), messages[1..].join(SEPARATOR));
    }
}
