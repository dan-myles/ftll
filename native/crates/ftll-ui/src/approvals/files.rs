//! Agent questions (U6): files attached to a question's answer. Picked or dropped on the card,
//! read by this machine's device worker (never here), and sent with the answer; the thread's
//! machine keeps them and names their paths in it. Only questions that take the user's own words
//! take files, as in T3 Code.

use crate::i18n::Translate;
use std::collections::HashMap;
use std::path::PathBuf;

use ftll_client::{Budget, DeviceEvent};
use ftll_protocol::composer::{MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, MAX_MESSAGE_BYTES};
use ftll_protocol::{ApprovalId, Attachment, AttachmentKind, Question};
use rune::{El, FileDialogOptions, Tx, row};

use crate::app::State;
use crate::composer::Pending;
use crate::theme::{Theme, motion, parts, radius, size, space, text};
use ftll_design::theme::brand::palette;

/// Whose read it is: the request and question it was attached to.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ReadFor {
    request: ApprovalId,
    question: Question,
}

/// Reads on their way for question cards, by read id.
#[derive(Debug, Default)]
pub(super) struct Reads(HashMap<u64, ReadFor>);

impl Reads {
    /// Whether any read for `request` is still on its way.
    pub(super) fn waiting(&self, request: &ApprovalId) -> bool {
        self.0.values().any(|r| r.request == *request)
    }
}

impl super::Draft {
    fn file_count(&self) -> usize {
        self.files.values().map(Vec::len).sum()
    }

    fn file_bytes(&self) -> usize {
        self.files.values().flatten().filter_map(|p| p.size).sum::<u64>() as usize
    }

    /// The files to send, by question key.
    pub(super) fn attachments(
        &self,
        questions: &[Question],
    ) -> std::collections::BTreeMap<String, Vec<Attachment>> {
        self.files
            .iter()
            .filter(|(key, files)| {
                !files.is_empty()
                    && questions
                        .iter()
                        .any(|q| q.custom && q.key == **key && self.matches(q))
            })
            .map(|(key, files)| (key.clone(), files.iter().map(Pending::attachment).collect()))
            .collect()
    }
}

impl State {
    /// Reads `paths` on this machine for one question of `request`; each joins the answer when
    /// its bytes arrive, if the draft is still there.
    pub(super) fn attach_to_answer(&mut self, request: &ApprovalId, question: &Question, paths: &[PathBuf]) {
        if !question.custom || !self.questions(request).is_some_and(|qs| qs.contains(question)) {
            return;
        }
        let Some(device) = self.device.clone() else {
            self.notice = Some(self.tr("Attaching files needs the desktop app.").into());
            return;
        };
        let draft = self.approvals.drafts.entry(request.clone()).or_default();
        draft.edit(question);
        let waiting = self
            .approvals
            .reads
            .0
            .values()
            .filter(|r| r.request == *request)
            .count();
        if draft.file_count() + waiting + paths.len() > MAX_ATTACHMENTS {
            self.notice = Some(localized!(
                self,
                "Couldn't attach: an answer can carry at most {MAX_ATTACHMENTS} files",
                "No se pudo adjuntar. Cada respuesta admite hasta {MAX_ATTACHMENTS} archivos"
            ));
            return;
        }
        // Each read may take what the answer has left; a file over it fails on its own.
        let left = MAX_MESSAGE_BYTES.saturating_sub(draft.file_bytes());
        let budget = Budget::new(left.min(MAX_ATTACHMENT_BYTES * paths.len().max(1)));
        for path in paths {
            let id = self.composer.next_id();
            self.approvals.reads.0.insert(
                id,
                ReadFor {
                    request: request.clone(),
                    question: question.clone(),
                },
            );
            device.read(id, path.clone(), budget.clone());
        }
        self.approvals.revision += 1;
    }

    /// Takes a read meant for a question card; `None` hands it back for the composer.
    pub(crate) fn answer_file_read(&mut self, event: DeviceEvent) -> Option<DeviceEvent> {
        let DeviceEvent::Read {
            request,
            path,
            result,
        } = event
        else {
            return Some(event);
        };
        let Some(owner) = self.approvals.reads.0.remove(&request) else {
            return Some(DeviceEvent::Read {
                request,
                path,
                result,
            });
        };
        self.approvals.revision += 1;
        // The draft went (answered, or the question settled): the file goes with it.
        let draft = self.approvals.drafts.get_mut(&owner.request)?;
        if !draft.matches(&owner.question) {
            return None;
        }
        match result {
            Ok(ftll_client::LocalFile::File { name, mime, data }) if data.len() <= MAX_ATTACHMENT_BYTES => {
                let id = self.composer.next_id();
                draft
                    .files
                    .entry(owner.question.key)
                    .or_default()
                    .push(Pending::bytes(id, name, mime, data));
            }
            Ok(ftll_client::LocalFile::File { name, .. }) => {
                self.notice = Some(localized!(
                    self,
                    "Couldn't attach {name}: it's over the limit for one file",
                    "No se pudo adjuntar {name} porque supera el límite por archivo"
                ));
            }
            Ok(ftll_client::LocalFile::Folder { .. }) => {
                self.notice = Some(localized!(
                    self,
                    "Couldn't attach {}: answers take files, not folders",
                    "No se pudo adjuntar {}. Las respuestas admiten archivos, no carpetas",
                    path.display()
                ));
            }
            Err(error) => {
                self.notice = Some(localized!(
                    self,
                    "Couldn't attach {}: {error}",
                    "No se pudo adjuntar {}: {error}",
                    path.display()
                ))
            }
        }
        None
    }

    pub fn remove_answer_file(&mut self, request: &ApprovalId, key: &str, id: u64) {
        if let Some(files) = self
            .approvals
            .drafts
            .get_mut(request)
            .and_then(|d| d.files.get_mut(key))
        {
            files.retain(|f| f.id != id);
            self.approvals.revision += 1;
        }
    }
}

/// The row under a question's field: its files as removable chips, then "Attach files".
pub(super) fn strip(th: &Theme, s: &State, id: &ApprovalId, index: usize, question: &Question) -> El {
    let language = th.language;
    let files = s
        .approvals
        .drafts
        .get(id)
        .filter(|d| d.matches(question))
        .and_then(|d| d.files.get(&question.key))
        .map(Vec::as_slice)
        .unwrap_or_default();
    let reading = s
        .approvals
        .reads
        .0
        .values()
        .filter(|r| r.request == *id && r.question == *question)
        .count();
    let mut strip = row()
        .key(format!("answer-files-{id}-{index}"))
        .w_full()
        .flex_wrap()
        .gap(space::X1)
        .center_y();
    for file in files {
        strip = strip.child(chip(th, id, &question.key, file));
    }
    if reading > 0 {
        let words = if reading == 1 {
            language.tr("Reading 1 file").to_owned()
        } else {
            localized!(language, "Reading {reading} files", "Leyendo {reading} archivos")
        };
        strip = strip.child(text::line(th, words, text::FIGURE).color(th.ink3).px(space::X1));
    }
    let (request, prompt) = (id.clone(), question.clone());
    strip.child(
        motion::hover(
            row()
                .key(format!("attach-answer-{id}-{index}"))
                .role("button")
                .label(localized!(
                    language,
                    "Attach files to {}",
                    "Adjuntar archivos a {}",
                    question.header
                ))
                .hit()
                .focusable(true)
                .h(size::PILL)
                .px(space::X2)
                .gap(space::X1 + 2.0)
                .center_y()
                .radius(radius::CHIP),
            th.hover,
        )
        .child(parts::glyph(parts::Glyph::Paperclip, th.ink3))
        .child(text::line(th, language.tr("Attach files"), text::UI).color(th.ink2))
        .on_press_tx(move |_: &mut State, tx: &mut Tx| {
            let (request, prompt) = (request.clone(), prompt.clone());
            let options = FileDialogOptions {
                title: language.tr("Attach files to your answer").into(),
                ..FileDialogOptions::default()
            };
            tx.open_files(options, move |s: &mut State, picked, _| {
                if let Ok(Some(paths)) = picked {
                    s.attach_to_answer(&request, &prompt, &paths);
                }
            });
        }),
    )
}

fn chip(th: &Theme, request: &ApprovalId, key: &str, file: &Pending) -> El {
    let kind = if file.kind == AttachmentKind::Image {
        th.tr("Image")
    } else {
        th.tr("File")
    };
    let (owner, question, id) = (request.clone(), key.to_owned(), file.id);
    let p = palette(th);
    row()
        .key(format!("answer-file-{request}-{id}"))
        .label(format!("{kind} {}", file.name))
        .min_h(30.)
        .max_w(240.)
        .min_w(0.)
        .shrink()
        .pl(9.)
        .gap(8.)
        .center_y()
        .radius(radius::ATTACHMENT)
        .fill(p.card)
        .border(1., p.border)
        .child(parts::glyph(parts::Glyph::Paperclip, p.muted_foreground))
        .child(
            text::clipped(th, file.name.clone(), text::NEW_THREAD_META)
                .color(p.foreground)
                .shrink()
                .min_w(0.),
        )
        .child(
            motion::hover(
                row()
                    .key(format!("remove-answer-file-{request}-{id}"))
                    .role("button")
                    .label(localized!(th, "Remove {}", "Quitar {}", file.name))
                    .hit()
                    .size(size::PILL, size::PILL)
                    .center()
                    .radius(radius::CHIP),
                th.hover,
            )
            .child(parts::glyph(parts::Glyph::Close, th.ink3))
            .on_press(move |s: &mut State| s.remove_answer_file(&owner, &question, id)),
        )
}
