//! Files and images waiting to go with the next message: pasted, dropped or picked. Their bytes
//! are read by `ftll_client::Device`, never here; a long paste becomes a text file.

use crate::i18n::Translate;
use std::path::PathBuf;
use std::sync::Arc;

use bytes::Bytes;
use ftll_client::{Budget, LocalFile};
use ftll_protocol::composer::{MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, MAX_MESSAGE_BYTES};
use ftll_protocol::{Attachment, AttachmentKind};
use rune::{ClipboardContent, El, FileDialogOptions, Image, SurfaceFit, Tx, el, row};

use crate::app::State;
use crate::theme::{Theme, motion, parts, radius, size, space, text};

/// Pasted text this long or longer goes as a file instead of into the prompt.
pub const LONG_PASTE_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, PartialEq)]
enum Source {
    Bytes {
        mime: String,
        /// Shared with the command that sends it; never copied.
        data: Bytes,
    },
    /// A path on the daemon's machine.
    Path(String),
}

/// An attachment in the composer, not sent yet.
#[derive(Debug, Clone)]
pub struct Pending {
    pub id: u64,
    pub name: String,
    pub kind: AttachmentKind,
    pub size: Option<u64>,
    source: Source,
    /// Shared with a saved draft until the send succeeds. Dropping the
    /// last chip releases the handle, even if its worker is still busy.
    pub(super) preview: Option<Image>,
}

// A decoder finishing doesn't change the contents of the draft.
impl PartialEq for Pending {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.kind == other.kind
            && self.size == other.size
            && self.source == other.source
    }
}

impl Pending {
    pub fn bytes(id: u64, name: String, mime: String, data: impl Into<Bytes>) -> Self {
        let data = data.into();
        let kind = if mime.starts_with("image/") {
            AttachmentKind::Image
        } else {
            AttachmentKind::File
        };
        Self {
            id,
            name,
            kind,
            size: Some(data.len() as u64),
            source: Source::Bytes { mime, data },
            preview: None,
        }
    }

    pub fn path(id: u64, path: String) -> Self {
        Self {
            id,
            name: path.clone(),
            kind: AttachmentKind::Path,
            size: None,
            source: Source::Path(path),
            preview: None,
        }
    }

    pub fn from_local(id: u64, file: LocalFile) -> Self {
        match file {
            LocalFile::File { name, mime, data } => Self::bytes(id, name, mime, data),
            LocalFile::Folder { path } => Self::path(id, path),
        }
    }

    pub fn attachment(&self) -> Attachment {
        match &self.source {
            Source::Bytes { mime, data } => Attachment::Inline {
                name: self.name.clone(),
                mime: mime.clone(),
                data: data.clone(),
            },
            Source::Path(path) => Attachment::Path { path: path.clone() },
        }
    }
}

fn size_label(size: Option<u64>) -> String {
    match size {
        None => String::new(),
        Some(bytes) if bytes < 1024 => format!(" · {bytes} B"),
        Some(bytes) if bytes < 1024 * 1024 => format!(" · {} KB", bytes / 1024),
        Some(bytes) => format!(" · {:.1} MB", bytes as f64 / (1024.0 * 1024.0)),
    }
}

fn megabytes(bytes: usize) -> usize {
    bytes / (1024 * 1024)
}

impl State {
    /// The device already read a dropped image into memory. Pasted PNGs
    /// take the same path. Share the bytes between the send and Rune's
    /// worker, which decodes only the first frame and wakes the window once.
    pub(super) fn attach_image(&mut self, id: u64, name: String, mime: String, bytes: &[u8]) {
        let encoded = Arc::<[u8]>::from(bytes);
        let mut pending = Pending::bytes(id, name, mime, Bytes::from_owner(encoded.clone()));
        pending.preview = self
            .images
            .as_ref()
            .map(|cache| cache.load_scaled(encoded, size::CHIP, 2.));
        self.composer.attachments.push(pending);
    }

    /// Whether the draft can take `more` attachments, one of them `bytes` long, within the
    /// message's limits. Checked before anything is copied.
    pub(crate) fn room_for(&self, bytes: usize, more: usize) -> Result<(), String> {
        if bytes > MAX_ATTACHMENT_BYTES {
            return Err(localized!(
                self,
                "it's {} MB; one attachment can be at most {} MB",
                "ocupa {} MB. Cada archivo admite hasta {} MB",
                megabytes(bytes),
                megabytes(MAX_ATTACHMENT_BYTES)
            ));
        }
        let count = self.composer.attachments.len() + self.composer.reading.len() + more;
        if count > MAX_ATTACHMENTS {
            return Err(localized!(
                self,
                "a message can carry at most {MAX_ATTACHMENTS} attachments",
                "un mensaje admite hasta {MAX_ATTACHMENTS} archivos"
            ));
        }
        let total = self.attached_bytes();
        if total + bytes > MAX_MESSAGE_BYTES {
            return Err(localized!(
                self,
                "the attachments would come to {} MB; a message can carry at most {} MB",
                "los archivos sumarían {} MB. El límite por mensaje es de {} MB",
                megabytes(total + bytes),
                megabytes(MAX_MESSAGE_BYTES)
            ));
        }
        // Files still being read share what's left; this takes its part before they do.
        if let Some(budget) = &self.composer.budget
            && !self.composer.reading.is_empty()
            && !budget.claim(bytes)
        {
            return Err(localized!(
                self,
                "files still being read leave room for only {} MB more",
                "los archivos en lectura solo dejan {} MB libres",
                megabytes(budget.left())
            ));
        }
        Ok(())
    }

    fn attached_bytes(&self) -> usize {
        self.composer
            .attachments
            .iter()
            .filter_map(|a| a.size)
            .sum::<u64>() as usize
    }

    /// The room every read on its way for this draft shares: the one already open, or, with none
    /// on their way, what the message has left.
    fn read_budget(&mut self) -> Budget {
        if !self.composer.reading.is_empty()
            && let Some(budget) = &self.composer.budget
        {
            return budget.clone();
        }
        let budget = Budget::new(MAX_MESSAGE_BYTES.saturating_sub(self.attached_bytes()));
        self.composer.budget = Some(budget.clone());
        budget
    }

    /// Reads each path on this machine; each becomes an attachment when its bytes arrive, if the
    /// draft it was attached to is still the one in the field.
    pub fn attach_paths(&mut self, paths: &[PathBuf]) {
        let Some(device) = self.device.clone() else {
            self.notice = Some(self.tr("Attaching files needs the desktop app.").into());
            return;
        };
        if let Err(why) = self.room_for(0, paths.len()) {
            self.notice = Some(localized!(
                self,
                "Couldn't attach: {why}",
                "No se pudo adjuntar: {why}"
            ));
            return;
        }
        let budget = self.read_budget();
        for path in paths {
            let id = self.composer.next_id();
            let owner = super::ReadFor {
                thread: self.selected.clone(),
                generation: self.composer.generation,
            };
            self.composer.reading.insert(id, owner);
            device.read(id, path.clone(), budget.clone());
        }
    }

    pub fn remove_attachment(&mut self, id: u64) {
        let removed: u64 = self
            .composer
            .attachments
            .iter()
            .filter(|a| a.id == id)
            .filter_map(|a| a.size)
            .sum();
        self.composer.attachments.retain(|a| a.id != id);
        if let Some(budget) = &self.composer.budget
            && !self.composer.reading.is_empty()
        {
            budget.release(removed as usize);
        }
    }

    /// Takes a paste the field shouldn't type in: images, files, and text too long for a prompt.
    pub fn paste(&mut self, content: &ClipboardContent) -> bool {
        if let Some(image) = content.image() {
            if let Err(why) = self.room_for(image.png().len(), 1) {
                self.notice = Some(localized!(
                    self,
                    "Couldn't attach the pasted image: {why}",
                    "No se pudo adjuntar la imagen pegada: {why}"
                ));
                return true;
            }
            let id = self.composer.next_id();
            let name = format!("pasted-image-{id}.png");
            self.attach_image(id, name, "image/png".into(), image.png());
            return true;
        }
        if !content.files().is_empty() {
            let files = content.files().to_vec();
            self.attach_paths(&files);
            return true;
        }
        let pasted = content.text();
        if pasted.len() >= LONG_PASTE_BYTES {
            if let Err(why) = self.room_for(pasted.len(), 1) {
                self.notice = Some(localized!(
                    self,
                    "Couldn't attach the pasted text: {why}",
                    "No se pudo adjuntar el texto pegado: {why}"
                ));
                return true;
            }
            let id = self.composer.next_id();
            let name = format!("pasted-text-{id}.txt");
            self.composer.attachments.push(Pending::bytes(
                id,
                name,
                "text/plain".into(),
                pasted.as_bytes().to_vec(),
            ));
            return true;
        }
        false
    }
}

/// The attach button: a native picker for files and folders.
pub fn attach_button(th: &Theme) -> El {
    let language = th.language;
    motion::hover(
        row()
            .key("attach")
            .role("button")
            .label(language.tr("Attach files"))
            .hit()
            .focusable(true)
            .size(size::PILL, size::PILL)
            .center()
            .radius(radius::CHIP),
        th.hover,
    )
    .child(crate::theme::icon::icon(&crate::theme::icon::PLUS, th.ink3))
    .on_press_tx(move |_: &mut State, tx: &mut Tx| {
        let options = FileDialogOptions {
            title: language.tr("Attach files").into(),
            ..FileDialogOptions::default()
        }
        .allow_directories(true);
        tx.open_files(options, |s: &mut State, picked, _| {
            if let Ok(Some(paths)) = picked {
                s.attach_paths(&paths);
            }
        });
    })
}

/// Pending attachments as removable chips.
pub fn strip(s: &State, th: &Theme) -> Option<El> {
    // Projects and scripts: review comments waiting for the next message.
    let review = crate::scripts::review::chip(s, th);
    // Context chips (U6)
    let contexts = super::context::chips(s, th);
    if s.composer.attachments.is_empty() && review.is_none() && contexts.is_empty() {
        return None;
    }
    // The context strip wraps. Each chip has a kind or preview, a name and a remove button.
    // A long name ends in an ellipsis. Other context (a review comment, an @ file) joins it.
    let mut strip = row()
        .key("attachments")
        .w_full()
        .flex_wrap()
        .px(space::X3)
        .pt(space::X3)
        .gap(space::X1);
    for pending in &s.composer.attachments {
        let kind = match pending.kind {
            AttachmentKind::Image => th.tr("Image"),
            AttachmentKind::File => th.tr("File"),
            AttachmentKind::Path => th.tr("Folder"),
            AttachmentKind::Skill => th.tr("Skill"),
        };
        let id = pending.id;
        let preview = pending.preview.as_ref().filter(|image| image.error().is_none());
        let leading = if let Some(image) = preview {
            let tile = el()
                .key(format!("attachment-preview-{id}"))
                .size(size::CHIP, size::CHIP)
                .radius(radius::CONTROL)
                .clip_rounded(radius::CONTROL)
                .fill(th.panel);
            if image.is_ready() {
                tile.child(
                    el().w_full()
                        .h_full()
                        .pixels_fit(image.pixels(), SurfaceFit::Fill), // design: a thumbnail of the attached file
                )
            } else {
                tile.center()
                    .child(parts::glyph(parts::Glyph::Paperclip, th.ink3))
            }
        } else {
            text::caption(th, kind)
        };
        // A pending attachment is a hairline key, like the toolbar's below it.
        strip = strip.child(
            parts::hairline_key(
                th,
                row()
                    .key(format!("attachment-{id}"))
                    .label(format!("{kind} {}", pending.name))
                    .h(size::PILL)
                    .max_w(280.0)
                    .min_w(0.0)
                    .shrink()
                    .pl(if preview.is_some() {
                        (size::PILL - size::CHIP) / 2.
                    } else {
                        space::X2
                    })
                    .gap(space::X1 + 2.0)
                    .center_y(),
            )
            .child(leading)
            .child(
                text::clipped(
                    th,
                    format!("{}{}", pending.name, size_label(pending.size)),
                    text::UI,
                )
                .color(th.ink)
                .shrink()
                .min_w(0.0),
            )
            .child(
                motion::hover(
                    row()
                        .key(format!("remove-attachment-{id}"))
                        .role("button")
                        .label(localized!(th, "Remove {}", "Quitar {}", pending.name))
                        .hit()
                        .size(size::PILL, size::PILL)
                        .center()
                        .radius(radius::CHIP),
                    th.hover,
                )
                .child(parts::glyph(parts::Glyph::Close, th.ink3))
                .on_press(move |s: &mut State| s.remove_attachment(id)),
            ),
        );
    }
    Some(strip.children(review).children(contexts))
}

/// Files dropped anywhere on the composer attach.
pub fn drop_target(card: El) -> El {
    card.on_drop_files(|s: &mut State, paths, _| s.attach_paths(paths))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_files_become_inline_attachments_and_folders_paths() {
        let file = Pending::from_local(
            1,
            LocalFile::File {
                name: "a.png".into(),
                mime: "image/png".into(),
                data: vec![1, 2].into(),
            },
        );
        assert_eq!(file.kind, AttachmentKind::Image);
        assert_eq!(
            file.attachment(),
            Attachment::Inline {
                name: "a.png".into(),
                mime: "image/png".into(),
                data: vec![1, 2].into()
            }
        );
        let folder = Pending::from_local(2, LocalFile::Folder { path: "/src".into() });
        assert_eq!(folder.attachment(), Attachment::Path { path: "/src".into() });
        assert_eq!(size_label(Some(2048)), " · 2 KB");
    }
}
