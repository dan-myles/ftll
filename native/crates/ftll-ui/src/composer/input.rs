//! The message field: what Return does, recalling sent prompts with ArrowUp, the stash on Cmd/Ctrl+S,
//! the length limit, and turning the draft into a command.

use crate::i18n::Translate;
use ftll_protocol::composer::Delivery;
use ftll_protocol::composer::MAX_PROMPT_CHARS;
use ftll_protocol::{Attachment, Command, TurnItemBody, TurnItemId};
use rune::{El, Key, KeyEvent, Tx, text_input};

use super::popovers::{self, Slash};
use super::prefs::SendKey;
use super::{Popover, Recall};
use crate::app::State;
use crate::theme::{Theme, motion, space, text};

/// "⌘" on macOS, "Ctrl" elsewhere: the modifier in shortcut hints.
pub fn mod_key() -> &'static str {
    if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" }
}

/// Characters in the draft.
pub fn length(s: &State) -> usize {
    s.composer.draft.text.chars().count()
}

pub fn too_long(s: &State) -> bool {
    length(s) > MAX_PROMPT_CHARS
}

/// The field's placeholder (DESIGN §11.1): what to do here, never key help (that is the send
/// button's tooltip).
fn placeholder(s: &State) -> String {
    if s.selected_archived() {
        return localized!(s, "Add a follow-up…", "Añade un mensaje…");
    }
    if let Some(name) = s.disconnected_commander() {
        return localized!(
            s,
            "Sends when {name} is back",
            "Se enviará cuando {name} vuelva a conectarse"
        );
    }
    if s.composer.editing.is_some() {
        return s.tr("Edit the queued message").into();
    }
    if s.running() {
        return match s.composer.prefs.follow_up {
            super::prefs::FollowUp::Queue => format!("{}…", s.tr("Queue a follow-up")),
            super::prefs::FollowUp::Steer => s.tr("Steer the agent").into(),
        };
    }
    if s.chief_selected() {
        s.tr("Message your construct").into()
    } else if s
        .current_thread()
        .and_then(|t| t.forked_from.as_ref())
        .is_some_and(|o| o.side_chat)
    {
        localized!(s, "Ask a side question…", "Haz una pregunta aparte…")
    } else if s.thread().is_some_and(|v| !v.items.is_empty()) {
        localized!(s, "Ask a follow-up…", "Haz otra pregunta…")
    } else {
        localized!(
            s,
            "Describe a change or ask a question…",
            "Describe un cambio o haz una pregunta…"
        )
    }
}

/// What Return does, and the other way, for the send button's tooltip.
pub fn send_help(s: &State) -> String {
    if s.selected_archived() {
        return localized!(
            s,
            "Restore this thread before sending. Your draft will stay here.",
            "Restaura este hilo antes de enviar. Se conservará el borrador."
        );
    }
    let enter = s.tr("Return");
    let shift_enter = s.tr("Shift+Return");
    let send = match s.composer.prefs.send_key {
        SendKey::Enter => enter.to_owned(),
        SendKey::ModEnter => format!("{}{enter}", mod_key()),
    };
    if let Some(name) = s.disconnected_commander() {
        return localized!(
            s,
            "{send} queues this message until {name} is back. Keep FTLL open.",
            "{send} deja el mensaje en cola hasta que {name} vuelva a conectarse. Mantén FTLL abierto."
        );
    }
    if s.running() {
        let (now, other) = match s.composer.prefs.follow_up {
            super::prefs::FollowUp::Queue => (s.tr("Queue"), s.tr("steer")),
            super::prefs::FollowUp::Steer => (s.tr("Steer"), s.tr("queue")),
        };
        let opposite = match s.composer.prefs.send_key {
            SendKey::Enter => format!("{}{enter}", mod_key()),
            SendKey::ModEnter => format!("{}{shift_enter}", mod_key()),
        };
        return localized!(
            s,
            "{now} a follow-up, {send}; {opposite} to {other}",
            "{now} con {send}. Pulsa {opposite} para {other}"
        );
    }
    let next = if s.composer.prefs.send_key == SendKey::Enter {
        enter
    } else {
        shift_enter
    };
    localized!(
        s,
        "Send, {send}. Send and move on, {}{next}",
        "Enviar con {send}. Enviar y continuar con {}{next}",
        mod_key()
    )
}

pub fn field(s: &State, th: &Theme, frost: bool) -> El {
    field_at(s, th, frost, false)
}

/// The field, `slim` for Construct's pill (G1): one 22 pt line high until the draft wraps.
pub(super) fn field_at(s: &State, th: &Theme, frost: bool, slim: bool) -> El {
    const MAX_HEIGHT: f32 = 260.;
    let style = ftll_design::theme::brand::geist(15., 400., 23.);
    let field = text_input(&s.composer.draft, th.text(style))
        // Spellcheck (U6)
        .spellcheck(crate::settings::spellcheck(s))
        .key("composer-input")
        .label(th.tr("Message"))
        .placeholder(placeholder(s), if frost { th.ink2 } else { th.ink3 })
        .color(th.ink)
        .w_full()
        .min_h(if slim { 22. } else { space::X12 + space::X2 })
        .px(if slim { 0. } else { 15. })
        .py(if slim { 0. } else { space::X4 })
        .return_inserts_newline(s.composer.prefs.send_key == SendKey::ModEnter)
        // Keep the editor at its natural height. Spring only its viewport so
        // Rune can scroll to the caret even on the first frame of a new line.
        .on_layout_tx(|s: &mut State, [_, _, _, height], tx| {
            let target = height.min(MAX_HEIGHT);
            if let Some(h) = &s.composer.draft_height {
                h.set(target);
                tx.live_only();
            } else {
                s.composer.draft_height = Some(rune::Live::new(target));
            }
        })
        .on_edit(|s: &mut State| &mut s.composer.draft)
        .on_input_change(|s: &mut State, tx| {
            // Local menus open on the first key. Remote results fade in on reply.
            let closed = matches!(s.composer.popover, Popover::Closed);
            s.draft_changed();
            if closed && matches!(s.composer.popover, Popover::Slash { .. } | Popover::Skills { .. }) {
                tx.animated();
            }
        })
        .on_input_key(key)
        .on_input_paste(|s: &mut State, content, _| s.paste(content))
        .on_submit(|s: &mut State, _| s.send_message());
    // Scroll the draft itself once the viewport reaches its height limit.
    let field = rune::col()
        .key("draft-viewport")
        .w_full()
        .max_h(MAX_HEIGHT)
        .scroll(rune::ScrollSpec::default())
        .child(field);
    let field = match &s.composer.draft_height {
        Some(height) if !th.reduced_motion => field.live_height(height.smooth(motion::SNAP)),
        _ => field,
    };
    rune::row()
        .key("composer-field")
        .w_full()
        .center_y()
        .child(field.grow(1.0).shrink().min_w(0.0))
}

/// The suggestion is its own action. Accepting it fills the draft without sending.
pub fn suggestion(s: &State, th: &Theme) -> Option<El> {
    let words = s
        .suggested_text()
        .filter(|_| s.disconnected_commander().is_none())?;
    Some(motion::screen(
        rune::row()
            .key("use-suggestion")
            .role("button")
            .hit()
            .w_full()
            .center_y()
            .gap(10.)
            .pb(11.)
            .label(format!("{}: {words}", th.tr("Use suggested prompt, Tab")))
            .child(
                text::clipped(th, words, text::ACTIVITY)
                    .color(th.ink3)
                    .shrink()
                    .min_w(0.),
            )
            .child(
                rune::row()
                    .border(1., th.line)
                    .radius(crate::theme::radius::EXCERPT)
                    .px(space::X2)
                    .py(3.)
                    .child(text::line(th, "Tab", text::TURN_META).color(th.ink3)),
            )
            .on_press_tx(|s: &mut State, tx: &mut Tx| {
                s.use_suggestion();
                tx.focus("composer-input", false);
            }),
    ))
}

/// Keys the field handles before the editor: the popover's, the opposite send, history, stash.
fn key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if s.suggestion_key(key) {
        return true;
    }
    if popovers::key(s, key) {
        if matches!(key.key, Key::Up | Key::Down)
            && let Some(target) = popovers::selected_key(s)
        {
            tx.scroll_into_view(target);
        }
        return true;
    }
    match &key.key {
        Key::Escape if s.composer.editing.is_some() => {
            s.composer.editing = None;
            s.composer.set_draft("");
            true
        }
        Key::Enter if key.mods.cmd && (s.composer.prefs.send_key == SendKey::Enter || key.mods.shift) => {
            if s.running() || s.composer.editing.is_some() {
                s.submit(true);
            } else {
                s.send_and_move(false);
            }
            true
        }
        Key::Up if !key.mods.shift && !key.mods.cmd => s.recall_older(),
        Key::Down if !key.mods.shift && !key.mods.cmd => s.recall_newer(),
        _ if key.is_command('s') && !key.mods.shift => {
            s.stash();
            tx.focus("composer-input", false);
            true
        }
        _ => false,
    }
}

impl State {
    /// After every edit: end a recall the user typed over, and open or close the popovers.
    pub(crate) fn draft_changed(&mut self) {
        self.composer.suggestion = Default::default();
        if self
            .composer
            .recall
            .as_ref()
            .is_some_and(|r| r.text != self.composer.draft.text)
        {
            self.composer.recall = None;
        }
        let (_, caret) = self.composer.draft.range();
        let token = popovers::token(&self.composer.draft.text, caret);
        if let Some(popovers::Token::Pull { start, query }) = &token {
            self.pull_references(*start, query);
            return;
        }
        if let Some(query) = self.composer.popover.update(token) {
            let picks = super::mentions::search(self, &query);
            if let Popover::Files { local, .. } = &mut self.composer.popover {
                *local = picks;
            }
            self.search_files(query);
        }
    }

    /// The thread's sent prompts, newest first.
    fn sent_prompts(&self) -> Vec<&str> {
        self.thread()
            .map(|view| {
                view.items
                    .iter()
                    .rev()
                    .filter_map(|item| match &item.body {
                        TurnItemBody::UserMessage { text, .. } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn recalling(&self) -> bool {
        match &self.composer.recall {
            Some(recall) => recall.text == self.composer.draft.text,
            None => self.composer.draft.text.is_empty(),
        }
    }

    /// ArrowUp in an empty field, or on a recalled prompt: the next older prompt.
    pub(crate) fn recall_older(&mut self) -> bool {
        if !self.recalling() {
            return false;
        }
        let back = self.composer.recall.as_ref().map_or(0, |r| r.back + 1);
        let Some(text) = self.sent_prompts().get(back).map(|t| (*t).to_owned()) else {
            return self.composer.recall.is_some();
        };
        self.composer.set_draft(text.clone());
        self.composer.recall = Some(Recall { back, text });
        true
    }

    pub(crate) fn recall_newer(&mut self) -> bool {
        let Some(recall) = self.composer.recall.clone() else {
            return false;
        };
        if recall.text != self.composer.draft.text {
            return false;
        }
        if recall.back == 0 {
            self.composer.recall = None;
            self.composer.set_draft("");
            return true;
        }
        let back = recall.back - 1;
        let text = self.sent_prompts()[back].to_owned();
        self.composer.set_draft(text.clone());
        self.composer.recall = Some(Recall { back, text });
        true
    }

    /// Cmd/Ctrl+S: put the draft aside, or bring the last one back into an empty field.
    pub fn stash(&mut self) {
        let text = self.composer.draft.text.clone();
        if text.trim().is_empty() {
            let Some(last) = self.composer.prefs.stash.pop() else {
                return;
            };
            self.composer.set_draft(last);
        } else {
            self.composer.prefs.push_stash(text);
            self.composer.draft.clear();
        }
        self.save_prefs();
    }

    pub fn send_message(&mut self) {
        self.submit(false);
    }

    /// Sends the draft. While the agent works, `opposite` steers when queueing is the default,
    /// and queues when steering is.
    pub fn submit(&mut self, opposite: bool) {
        // Fleet UI: a machine known to be offline gets the message when it's back.
        let when_back = crate::machines::thread::selected_offline(self);
        self.submit_to(opposite, when_back);
    }

    /// Sends the draft, through the commander to wait for the thread's machine when `when_back`.
    pub(crate) fn submit_to(&mut self, opposite: bool, when_back: bool) {
        self.submit_then(opposite, when_back, None);
    }

    pub(super) fn submit_then(
        &mut self,
        opposite: bool,
        when_back: bool,
        after: Option<super::send_options::After>,
    ) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        if self.comparing_draft() || self.composer.logins.changing.is_some() {
            return;
        }
        if self.chief_selected() && self.chief_paused() {
            self.notice = Some(self.tr("Resume Construct to send your draft.").into());
            return;
        }
        let text = self.composer.draft.text.trim().to_owned();
        if let Some(id) = self.composer.editing.clone() {
            if !text.is_empty() && self.send(Command::QueueUpdate { thread, id, text }).is_some() {
                self.composer.editing = None;
                self.composer.set_draft("");
            }
            return;
        }
        // Projects and scripts: review comments are context enough to send.
        let reviewed = !self.scripts.review.of(&thread).is_empty();
        // Context chips (U6): so are a terminal's excerpts.
        let reviewed = reviewed || !self.composer.contexts.is_empty();
        if text.is_empty() && self.composer.attachments.is_empty() && !reviewed {
            return;
        }
        if self.selected_archived() {
            self.ask_restore(thread);
            return;
        }
        if too_long(self) {
            self.notice = Some(localized!(
                self,
                "The message is over {MAX_PROMPT_CHARS} characters. Attach long text as a file.",
                "El mensaje supera los {MAX_PROMPT_CHARS} caracteres. Adjunta los textos largos como archivo."
            ));
            return;
        }
        if self.composer.reading() {
            self.notice = Some(
                self.tr("Wait until the attached files are read, then send.")
                    .into(),
            );
            return;
        }
        if text.split_whitespace().next() == Some("/goal") {
            if self.running() {
                self.notice = Some(
                    self.tr("Stop the current run or wait for it to finish before changing the goal.")
                        .into(),
                );
                return;
            }
            if !self
                .composer_commands()
                .iter()
                .any(|c| c.name == "goal" && c.skill.is_none())
            {
                self.notice = Some(self.tr("This session has no goal command available.").into());
                return;
            }
        }
        if let Some(slash) = popovers::parse_slash(&text, self.composer_commands()) {
            self.run_slash(slash);
            return;
        }
        let mut attachments: Vec<Attachment> =
            self.composer.attachments.iter().map(|a| a.attachment()).collect();
        for path in &self.composer.mentions {
            let written = format!("@{path}");
            if text.contains(&written)
                && !attachments
                    .iter()
                    .any(|a| matches!(a, Attachment::Path { path: p } if p == path))
            {
                attachments.push(Attachment::Path { path: path.clone() });
            }
        }
        // `$` skills (U6): each skill the text names loads with it.
        attachments.extend(popovers::named_skills(&text, self.composer_commands()));
        let follow_up = if opposite {
            self.composer.prefs.follow_up.other()
        } else {
            self.composer.prefs.follow_up
        };
        let delivery = if self.running() {
            follow_up.delivery()
        } else {
            Delivery::Queue
        };
        // Projects and scripts: review comments on the diff ride the message as context.
        let text = self.review_text(&thread, text);
        // Context chips (U6)
        let text = super::context::with_contexts(text, &self.composer.contexts);
        let command = Command::MessageSend {
            thread: thread.clone(),
            text,
            attachments,
            delivery,
        };
        if self.send_draft_then(command, when_back, after) {
            self.review_sent(&thread);
            self.composer.draft.clear();
            self.composer.attachments.clear();
            self.composer.mentions.clear();
            self.composer.contexts.clear();
            self.composer.recall = None;
            self.composer.popover = Popover::Closed;
        }
    }

    pub(crate) fn run_slash(&mut self, slash: Slash) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        if self.selected_archived() {
            self.ask_restore(thread);
            return;
        }
        let sent = match slash {
            Slash::Model => {
                self.open_model_picker();
                true
            }
            Slash::Side(question) => {
                self.ask_side_chat(crate::windows::First::Question(question));
                return;
            }
            Slash::Compact => self.send(Command::ThreadCompact { thread }).is_some(),
            Slash::Clear => self.send(Command::ThreadClear { thread }).is_some(),
            Slash::Backend { name, arguments } => self
                .send(Command::SlashCommandRun {
                    thread,
                    name,
                    arguments,
                })
                .is_some(),
        };
        if sent {
            self.composer.draft.clear();
            self.composer.popover = Popover::Closed;
        }
    }

    /// "Edit from here": rewinds the conversation to before `item` and puts its text back.
    pub fn edit_from(&mut self, item: TurnItemId) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        let text = self.thread().and_then(|view| {
            view.items
                .iter()
                .find(|i| i.id == item)
                .and_then(|i| match &i.body {
                    TurnItemBody::UserMessage { text, .. } => Some(text.clone()),
                    _ => None,
                })
        });
        let Some(text) = text else { return };
        if self.send(Command::ThreadRewind { thread, item }).is_some() {
            self.composer.set_draft(text);
        }
    }
}
