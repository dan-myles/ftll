//! What the design needs the app to remember between frames: the texture setting, the 12 fps
//! pace of live dither, the decode of the bar's state label, and the window's one transient blur.

use ftll_protocol::{ThreadId, ThreadStatus};
use rune::{Cx, Tx};

use crate::app::State;
use crate::theme::glass::{Admission, BlurSlot};
use crate::theme::motion::{Decode, Pacer};
use crate::theme::{Status, Texture, Theme};

#[derive(Debug, Default)]
pub struct Appearance {
    /// How much dither the app draws. There is no Settings screen yet, so it stays `Full` unless
    /// a scene sets it.
    pub texture: Texture,
    /// Steps the thinking strip while a reply streams.
    pub pacer: Pacer,
    /// The bar's state label as last drawn, the thread it was about, and its decode since it
    /// changed.
    pub label: Option<(Status, &'static str)>,
    pub label_of: Option<ThreadId>,
    pub decode: Decode,
    /// The window's one transient blur, and what each transient surface drew with.
    pub blur: BlurSlot,
    pub menu: Admission,
    pub confirm: Admission,
    pub toast: Admission,
    pub settings: Admission,
    // Fleet UI
    pub machines: Admission,
    // Design hill-climb: how the panes sit on the window, and how the open thread is marked.
    pub look: ftll_design::window::WindowLook,
    pub selection: Selection,
}

/// How the sidebar marks the open thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Selection {
    /// A `select` fill.
    #[default]
    Fill,
    /// A hairline ring, no fill.
    Outline,
    /// A `raised` fill with a contact shadow: lifted, never glowing.
    Lift,
}

/// The keys the transient surfaces' glass carry, as the blur slot knows them.
pub const MENU_GLASS: &str = "context-menu";
pub const CONFIRM_GLASS: &str = "confirm-delete-glass";
pub const TOAST_GLASS: &str = "undo-toast-glass";

impl State {
    /// The theme this frame draws with: the system's appearance and preferences, and the app's
    /// texture setting.
    pub fn theme(&self, cx: &Cx<State>) -> Theme {
        // Settings and providers: this device's motion and text size.
        let device = |key: &str| crate::settings::device_str(self, key);
        // Light or dark is the window's colour scheme (Settings and the palette set it), which
        // the system reports back.
        let dark = cx.system_dark();
        let reduced = match device("appearance.motion").as_str() {
            "full" => false,
            "reduced" => true,
            _ => cx.system_reduced_motion(),
        };
        let scale = match device("appearance.text_size").as_str() {
            "small" => 0.92,
            "large" => 1.12,
            _ => 1.0,
        };
        Theme::new(dark)
            .reduced_motion(reduced)
            .solid(cx.system_reduced_transparency())
            .text_scale(cx.system_text_scale() * scale)
            .texture(self.appearance.texture)
    }

    /// What the bar's state label says about the selected thread, if anything.
    pub fn state_label(&self) -> Option<(Status, &'static str)> {
        if self.running() {
            return Some((Status::Running, "Agent running"));
        }
        let id = self.selected.as_ref()?;
        let status = self
            .thread()
            .map(|v| v.thread.status)
            .or_else(|| self.store.shell.thread(id).map(|t| t.status))?;
        match status {
            ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput => {
                Some((Status::Waiting, "Waiting on you"))
            }
            ThreadStatus::Failed => Some((Status::Failed, "Failed")),
            _ => None,
        }
    }

    /// Whether live dither is on screen: the thinking strip under a streaming reply.
    pub fn live(&self) -> bool {
        // Add over SSH can cover either the app or setup.
        if crate::machines::ssh::live(self) {
            return true;
        }
        if self.onboarding.open {
            return self.onboarding.live();
        }
        // The selected thread keeps running behind these pages.
        if self.sidebar.settings
            || self.machines.open
            || self.pulls.open.is_some()
            || self.hub.automations.open
            || (self.hub.open.is_none() && self.queue.open.is_some())
        {
            return false;
        }
        if self.memory_hides_chat() {
            return crate::hub::dreams::live(self);
        }
        (self.running() || crate::machines::transfer::live(self))
            && !self.board_hides_chat()
            && !self.artifacts_hide_chat()
            // Hub finish (H11): and so does its Threads tab.
            && !self.threads_hide_chat()
            // Named swarms (H7): and so does a named swarm's Drive.
            && !self.drive_hides_chat()
            // Batches (H10): and so does an open batch.
            && !self.batch_hides_chat()
    }

    /// The design's share of the app's poll. True when something it draws changed.
    pub fn poll_motion(&mut self, now: f64, tx: &mut Tx) -> bool {
        BlurSlot::poll(self, tx, |s: &mut State| &mut s.appearance.blur);
        // A reduced mark stays visible in its resting pose without waking the window.
        let reduced = self.motion.reduced();
        let live = !reduced && self.live();
        let mut changed = self.appearance.pacer.poll(live, now, tx);
        let label = self.state_label();
        let same_thread = self.appearance.label_of == self.selected;
        if label != self.appearance.label || !same_thread {
            // A thread's state changing decodes its new label; opening another thread, or a
            // label going away, just draws what is there.
            if !reduced && same_thread && label.is_some() {
                self.appearance.decode.start(now);
            } else {
                self.appearance.decode = Decode::default();
            }
            self.appearance.label = label;
            self.appearance.label_of.clone_from(&self.selected);
            changed = true;
        }
        if reduced {
            self.appearance.decode = Decode::default();
        }
        changed | self.appearance.decode.poll(now, tx)
    }

    /// Admits the context menu's glass to the window's blur as it mounts.
    pub fn admit_menu(&mut self) {
        BlurSlot::admit(self, MENU_GLASS, |s: &mut State| {
            let a = &mut s.appearance;
            (&mut a.blur, &mut a.menu)
        });
    }

    pub fn admit_confirm(&mut self) {
        BlurSlot::admit(self, CONFIRM_GLASS, |s: &mut State| {
            let a = &mut s.appearance;
            (&mut a.blur, &mut a.confirm)
        });
    }

    pub fn admit_toast(&mut self) {
        BlurSlot::admit(self, TOAST_GLASS, |s: &mut State| {
            let a = &mut s.appearance;
            (&mut a.blur, &mut a.toast)
        });
    }
}
