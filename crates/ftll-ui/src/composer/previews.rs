//! Previews of a sent message's images. Transcripts carry only what was attached (name, type,
//! size); the bytes are read back from ftlld with `attachment.read` when the user opens a preview,
//! and only the last few previews stay decoded.

use std::collections::VecDeque;
use std::sync::Arc;

use ftll_protocol::{AttachmentBytes, Command, TurnItemId};
use rune::image::Image;

use super::Asked;
use crate::app::State;

/// How many previews stay open at once; opening another closes the oldest.
pub const KEPT: usize = 6;

#[derive(Debug, Clone)]
pub enum Preview {
    Loading,
    Shown(Image),
    Failed(String),
}

/// Open previews, oldest first, by message and attachment position.
#[derive(Debug, Default)]
pub struct Previews(VecDeque<((TurnItemId, u32), Preview)>);

impl Previews {
    pub fn get(&self, item: &TurnItemId, position: u32) -> Option<&Preview> {
        self.0
            .iter()
            .find(|((i, p), _)| i == item && *p == position)
            .map(|(_, preview)| preview)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn remove(&mut self, item: &TurnItemId, position: u32) -> bool {
        let before = self.0.len();
        self.0.retain(|((i, p), _)| !(i == item && *p == position));
        self.0.len() != before
    }

    fn open(&mut self, item: TurnItemId, position: u32, preview: Preview) {
        self.remove(&item, position);
        self.0.push_back(((item, position), preview));
        while self.0.len() > KEPT {
            self.0.pop_front();
        }
    }

    /// Fills in a preview still open; one closed meanwhile stays closed.
    fn arrived(&mut self, item: &TurnItemId, position: u32, preview: Preview) {
        if let Some((_, open)) = self.0.iter_mut().find(|((i, p), _)| i == item && *p == position) {
            *open = preview;
        }
    }
}

impl State {
    /// Opens the preview of attachment `position` of the sent message `item`, or closes it.
    pub fn toggle_preview(&mut self, item: TurnItemId, position: u32) {
        if self.composer.previews.remove(&item, position) {
            return;
        }
        let Some(thread) = self.selected.clone() else {
            return;
        };
        self.composer
            .previews
            .open(item.clone(), position, Preview::Loading);
        self.composer_ask(
            Command::AttachmentRead {
                thread,
                item: item.clone(),
                position,
            },
            Asked::Attachment(item, position),
        );
    }

    /// What `attachment.read` answered for an open preview; `None` when it failed.
    pub(super) fn preview_arrived(
        &mut self,
        item: &TurnItemId,
        position: u32,
        bytes: Option<&AttachmentBytes>,
    ) {
        let preview = match (bytes, &self.images) {
            (Some(bytes), Some(images)) if bytes.mime.starts_with("image/") => {
                Preview::Shown(images.load(Arc::<[u8]>::from(bytes.data.as_ref())))
            }
            (Some(_), Some(_)) => Preview::Failed("This attachment isn't an image.".into()),
            (Some(_), None) => Preview::Failed("Previews show in the desktop app.".into()),
            (None, _) => Preview::Failed("Couldn't load the preview.".into()),
        };
        self.composer.previews.arrived(item, position, preview);
    }
}
