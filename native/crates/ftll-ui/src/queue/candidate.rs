//! Only the open Autopilot decision holds source. Its answer names both the
//! queue entry and the commit that supplied the displayed patch.

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Theme, kit, parts, space, text};
use ftll_client::Update;
use ftll_protocol::{Command, Reply, RequestId, autopilot as ap, queue::Entry};
use rune::{El, col};
use rune_kit::diff::DiffState;

#[derive(Default)]
pub(super) struct Preview {
    key: String,
    loading: Option<RequestId>,
    oid: Option<String>,
    diff: DiffState,
    error: Option<String>,
}

pub(super) fn offered(e: &Entry) -> bool {
    e.key.starts_with("autopilot:") && e.options.iter().any(|label| label == ap::ALLOW)
}

pub(super) fn sync(s: &mut State) {
    let Some(e) = s
        .queue
        .open
        .as_deref()
        .and_then(|key| super::entry(s, key))
        .filter(|e| offered(e))
    else {
        if !s.queue.candidate.key.is_empty() {
            s.queue.candidate = Preview::default();
        }
        return;
    };
    if e.key == s.queue.candidate.key {
        return;
    }
    let key = e.key.clone();
    let thread = e.thread.clone();
    s.approvals
        .reset_candidate_choice(&ftll_protocol::ApprovalId(key.clone()));
    let loading = thread.filter(|_| s.outbox.is_some()).and_then(|thread| {
        s.send(Command::Autopilot(ap::Command::Candidate {
            thread,
            entry: key.clone(),
        }))
    });
    s.queue.candidate = Preview {
        key,
        loading,
        ..Default::default()
    };
}

impl Preview {
    pub(super) fn oid(&self, key: &str) -> Option<&str> {
        self.oid.as_deref().filter(|_| self.key == key)
    }

    pub(super) fn display(&mut self, oid: &str, diff: &str) {
        let files = rune_kit::diff::parse(diff);
        // Rune accepts truncated hunks and adjusts their line counts. An
        // approval must cover the complete patch Git reported.
        let mut headers = diff.lines().filter(|line| line.starts_with("@@ "));
        let complete = files.iter().flat_map(|f| &f.hunks).all(|hunk| {
            headers
                .next()
                .is_some_and(|header| header.split(" @@").next() == hunk.header().split(" @@").next())
        }) && headers.next().is_none();
        if oid.len() != 40
            || !oid.bytes().all(|b| b.is_ascii_hexdigit())
            || !complete
            || files.is_empty()
            || files.iter().any(|file| file.binary || file.hunks.is_empty())
            || files.len()
                != diff
                    .lines()
                    .filter(|line| line.starts_with("diff --git "))
                    .count()
        {
            self.oid = None;
            self.error = Some("The full change could not be displayed.".into());
            return;
        }
        self.diff = DiffState::new(files);
        self.diff.set_wrap(true);
        self.oid = Some(oid.to_owned());
    }
}

pub(super) fn reply(s: &mut State, update: &Update) {
    let preview = &mut s.queue.candidate;
    let Some(request) = preview.loading.as_ref() else {
        return;
    };
    if s.queue.open.as_ref() != Some(&preview.key) {
        return;
    }
    match update {
        Update::Replied {
            request: id,
            reply: Reply::Autopilot(ap::Reply::Candidate { entry, oid, diff }),
        } if request == id && entry == &preview.key => preview.display(oid, diff),
        Update::Failed {
            request: id, error, ..
        } if request == id => preview.error = Some(error.message.clone()),
        _ => return,
    }
    preview.loading = None;
    s.sync_item();
}

pub(super) fn view(s: &State, th: &Theme, e: &Entry) -> Option<El> {
    if !offered(e) {
        return None;
    }
    let preview = &s.queue.candidate;
    let Some(oid) = preview.oid(&e.key) else {
        if preview.loading.is_some() {
            return Some(text::para(th, th.tr("Loading the diff."), text::UI).color(th.ink2));
        }
        return Some(parts::failure(
            th,
            preview
                .error
                .as_deref()
                .unwrap_or_else(|| th.tr("Not connected to this machine yet.")),
        ));
    };
    let diff = kit::diff_view(
        th,
        "candidate-diff",
        |s: &State| &s.queue.candidate.diff,
        |s: &mut State| &mut s.queue.candidate.diff,
    )
    .focusable(true)
    .scroll_bar(true)
    .build(s, &kit::kit(th));
    Some(
        col()
            .key("candidate-review")
            .w_full()
            .gap(space::X2)
            .child(text::para(th, oid, text::CODE).color(th.ink2).selectable(true))
            .child(diff.w_full().h(204.)),
    )
}
