//! The linked PR in the Code inspector. Read the same page as Pull requests
//! without changing the user's selection or pending edits in that screen.
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Status, Theme, glass, icon, parts, text};
use ftll_client::Update;
use ftll_design::theme::brand;
use ftll_protocol::{Command, ProjectId, Reply, RequestId, ThreadId, git::ThreadPr, pulls};
use rune::{El, Tx, col, row};

#[derive(Debug)]
pub(super) struct Inspector {
    pub(super) thread: ThreadId,
    pub(super) project: ProjectId,
    pub(super) link: ThreadPr,
    pub(super) reading: Option<RequestId>,
    pub(super) page: Option<Box<pulls::View>>,
}

impl Inspector {
    fn matches(&self, s: &State) -> bool {
        s.git.open
            && !s.chief_visible()
            && s.git.tab == super::Tab::Pr
            && Some(&self.thread) == s.selected.as_ref()
            && s.current_thread().is_some_and(|t| t.project == self.project)
            && s.thread_pr() == Some(&self.link)
            && matches!(s.store.connection, ftll_client::Connection::Connected { .. })
            && s.linked_repository(&self.project, &self.link)
    }

    pub(super) fn update(&mut self, update: &Update) {
        let Some(id) = self.reading.as_ref() else { return };
        match update {
            Update::Replied { request, reply } if request == id => {
                self.reading = None;
                if let Reply::Pulls(pulls::Reply::View { view }) = reply
                    && view.row.number == self.link.number
                    && view.url == self.link.url
                    && view.row.head == self.link.head
                    && view.row.base == self.link.base
                {
                    self.page = Some(view.clone());
                }
            }
            Update::Failed { request, .. } if request == id => self.reading = None,
            _ => {}
        }
    }
}

pub(super) fn poll(s: &mut State) {
    if !s.git.open
        || s.chief_visible()
        || s.git.tab != super::Tab::Pr
        || s.pulls.open.is_some()
        || !matches!(s.store.connection, ftll_client::Connection::Connected { .. })
    {
        s.git.inspector = None;
        return;
    }
    if s.git.inspector.as_ref().is_some_and(|current| current.matches(s)) {
        return;
    }
    s.git.inspector = None;
    let Some(thread) = s.current_thread() else { return };
    let Some(link) = s.thread_pr() else { return };
    if !s.linked_repository(&thread.project, link) {
        return;
    }
    let project = thread.project.clone();
    let thread = thread.id.clone();
    let link = link.clone();
    let Some(outbox) = &s.outbox else { return };
    let reading = outbox.send(Command::Pulls(pulls::Command::View {
        project: project.clone(),
        number: link.number,
    }));
    s.git.inspector = Some(Inspector {
        thread,
        project,
        link,
        reading: Some(reading),
        page: None,
    });
}

pub(super) fn page(s: &State) -> Option<&pulls::View> {
    s.git.inspector.as_ref().filter(|i| i.matches(s))?.page.as_deref()
}

/// Enter the existing PR review screen. It reads the head again before it
/// will submit the merge and drops confirmation if the branch changed.
pub(super) fn review(s: &mut State) {
    if !s.merge_ready() {
        return;
    }
    let Some(page) = page(s).cloned() else {
        return;
    };
    let Some(project) = s.current_project() else {
        return;
    };
    s.open_linked_merge(project, page);
}

pub(super) fn summary(th: &Theme, page: &pulls::View) -> El {
    let mut details = col().w_full().gap(9.).py(16.).border_sides(glass::TOP, th.line);
    if !page.body.trim().is_empty() {
        let summary: String = page
            .body
            .trim()
            .split("\n\n")
            .next()
            .unwrap_or_default()
            .chars()
            .take(420)
            .collect();
        details = details
            .child(text::line(th, th.tr("Summary"), brand::geist(14., 500., 22.)).color(th.ink))
            .child(
                text::para(th, summary, brand::geist(14., 400., 23.))
                    .wrap_anywhere()
                    .max_h(92.)
                    .clip_rounded(0.)
                    .color(th.ink2),
            );
    }
    let pr = &page.row;
    let files = page.files.len();
    let count = match files {
        1 => localized!(th, "1 file changed", "1 archivo modificado"),
        _ => localized!(th, "{files} files changed", "{files} archivos modificados"),
    };
    let number = pr.number;
    let open = move |s: &mut State| {
        let Some(project) = s.current_project() else {
            return;
        };
        s.open_linked_files(project, number);
    };
    if files > 0 {
        details = details.child(
            row()
                .w_full()
                .center_y()
                .gap(10.)
                .h(43.)
                .border_sides(glass::TOP, th.line)
                .child(text::line(th, count, brand::geist(14., 500., 22.)).color(th.ink))
                .child(crate::thread::diff::counts(th, pr.additions, pr.deletions))
                .child(row().grow(1.))
                .child(
                    parts::icon_button(th, &icon::CHEVRON_RIGHT, th.tr("View files"))
                        .key("pr-show-files")
                        .on_press(open),
                ),
        );
        let folder = page.files[0]
            .path
            .rsplit_once('/')
            .map(|(dir, _)| dir)
            .filter(|dir| {
                page.files.iter().take(4).all(|file| {
                    file.path
                        .rsplit_once('/')
                        .is_some_and(|(parent, _)| parent == *dir)
                })
            });
        if let Some(dir) = folder {
            details = details.child(
                row()
                    .w_full()
                    .gap(9.)
                    .center_y()
                    .child(icon::small(&icon::FOLDER, th.ink3))
                    .child(
                        text::clipped(th, dir, brand::mono(12., 400., 20.))
                            .color(th.ink3)
                            .shrink(),
                    ),
            );
        }
        for (i, file) in page.files.iter().take(4).enumerate() {
            let name = if folder.is_some() {
                file.path.rsplit('/').next().unwrap_or(&file.path)
            } else {
                &file.path
            };
            details = details.child(
                row()
                    .key(format!("pr-file-{i}"))
                    .w_full()
                    .center_y()
                    .gap(10.)
                    .h(24.)
                    .child(icon::small(&icon::FILE_TEXT, brand::palette(th).copper))
                    .child(
                        text::clipped(th, name, brand::geist(13., 450., 20.))
                            .color(th.ink)
                            .shrink()
                            .grow(1.),
                    )
                    .child(crate::thread::diff::counts(th, file.additions, file.deletions)),
            );
        }
        if files > 4 {
            let n = files - 4;
            details = details.child(
                text::line(th, localized!(th, "{n} more files", "{n} archivos más"), text::UI).color(th.ink3),
            );
        }
    }
    details
}

pub(super) fn status(th: &Theme, title: &str, value: &str, mark: Status) -> El {
    row()
        .w_full()
        .center_y()
        .h(44.)
        .gap(8.)
        .border_sides(glass::TOP, th.line)
        .child(text::line(th, title, brand::geist(14., 400., 21.)).color(th.ink2))
        .child(row().grow(1.))
        .child(parts::mark(th, mark))
        .child(
            text::clipped(th, value, brand::geist(13., 450., 21.))
                .color(if mark == Status::Done {
                    brand::palette(th).sage
                } else {
                    th.ink2
                })
                .shrink(),
        )
}

pub(super) fn header(th: &Theme, pr: &ThreadPr) -> El {
    let url = pr.url.clone();
    let head = pr.head.clone();
    let color = if pr.state.is_open() {
        brand::palette(th).sage
    } else {
        th.ink3
    };
    let state = th.tr(super::actions::state_text(pr.state));
    col()
        .w_full()
        .gap(13.)
        .pb(14.)
        .child(
            row()
                .w_full()
                .gap(9.)
                .center_y()
                .child(icon::icon(&icon::GIT_PULL_REQUEST, color))
                .child(text::line(th, state, brand::geist(14., 500., 22.)).color(color))
                .child(text::line(th, format!("#{}", pr.number), text::UI).color(th.ink3))
                .child(row().grow(1.))
                .child(
                    parts::Button::new(th.tr("Open PR"))
                        .tone(parts::Tone::Quiet)
                        .build_paper(th)
                        .key("pr-open")
                        .child(icon::small(&icon::EXTERNAL_LINK, th.ink3))
                        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                            if tx.open_url(&url).is_err() {
                                tx.copy(url.clone());
                                s.transcript.toast = Some(localized!(s, "Copied {url}", "Se copió {url}"));
                            }
                        }),
                ),
        )
        .child(
            text::para(th, pr.title.clone(), brand::geist(18., 550., 26.))
                .key("pr-head")
                .wrap_anywhere()
                .color(th.ink),
        )
        .children((!head.is_empty()).then(|| {
            row()
                .key("pr-branch")
                .w_full()
                .center_y()
                .gap(10.)
                .child(
                    text::clipped(th, &head, brand::mono(13., 400., 20.))
                        .color(brand::palette(th).copper)
                        .shrink(),
                )
                .child(text::line(th, "→", text::UI).color(th.ink3))
                .child(
                    text::clipped(th, &pr.base, brand::mono(13., 400., 20.))
                        .color(th.ink)
                        .shrink(),
                )
                .child(row().grow(1.))
                .child(
                    parts::icon_button(th, &icon::COPY, th.tr("Copy branch name"))
                        .key("pr-copy-head")
                        .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(head.clone())),
                )
        }))
}
