//! What the design needs the app to remember between frames: the texture setting, the 12 fps
//! pace of live dither and the window's one transient blur.

mod print;

use crate::i18n::Translate;
use ftll_protocol::ThreadStatus;
use rune::{Cx, Tx};

use crate::app::State;
use crate::theme::glass::{Admission, BlurSlot};
use crate::theme::motion::Pacer;
use crate::theme::{Status, Texture, Theme};

#[derive(Debug, Default)]
pub struct Appearance {
    prints: print::Prints,
    /// How much dither the app draws. There is no Settings screen yet, so it stays `Full` unless
    /// a scene sets it.
    pub texture: Texture,
    /// Steps the thinking strip while a reply streams.
    pub pacer: Pacer,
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
        let mut th = Theme::new(dark)
            .reduced_motion(reduced)
            .solid(cx.system_reduced_transparency())
            .text_scale(cx.system_text_scale() * scale)
            .texture(self.appearance.texture);
        th.language = self.keys.remembered.language;
        th
    }

    /// What the bar's state label says about the selected thread, if anything.
    pub fn state_label(&self) -> Option<(Status, &'static str)> {
        let id = self.selected.as_ref()?;
        let status = self
            .thread()
            .map(|v| v.thread.status)
            .or_else(|| self.store.shell.thread(id).map(|t| t.status))?;
        match status {
            ThreadStatus::Running => Some((Status::Running, self.tr("Agent running"))),
            ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput => {
                Some((Status::Waiting, self.tr("Waiting on you")))
            }
            ThreadStatus::Failed => Some((Status::Failed, self.tr("Failed"))),
            _ => None,
        }
    }

    /// Match the visible transcript. The sidebar status can outlive a failed
    /// load, and an idle thread still shows a moving strip while loading.
    fn transcript_live(&self) -> bool {
        match self.thread() {
            Some(view) => crate::thread::working(view) && !self.transcript.tail_hidden,
            None => {
                matches!(self.store.connection, ftll_client::Connection::Connected { .. })
                    && self
                        .selected
                        .as_ref()
                        .is_some_and(|id| !self.store.unavailable.contains_key(id))
            }
        }
    }

    /// Whether anything on screen needs the live pacer.
    pub fn live(&self) -> bool {
        // Add over SSH can cover either the app or setup.
        if crate::machines::ssh::live(self) {
            return true;
        }
        // Roles (O2): waiting for a commander to approve this app.
        if crate::machines::asking_live(self) {
            return true;
        }
        // Connection lamp (O2): a reconnect counts its seconds; "Back" fades.
        if crate::connection::live(self) {
            return true;
        }
        if self.onboarding.open {
            return self.onboarding.live()
                || self.machines.connect.as_ref().is_some_and(|c| c.busy.is_some());
        }
        if self.scripts.clone_live() {
            return true;
        }
        // The selected thread keeps running behind these pages.
        if self.sidebar.settings
            || self.projects_visible()
            || self.machines.open
            || self.feedback.open
            || self.pulls.open.is_some()
            || self.hub.automations.open
            // Swarms on the rail (B1)
            || self.swarms.open
            || self.git.overview.is_some()
            || self.viewing_project_overview()
            || (self.hub.open.is_none() && self.queue.open.is_some())
        {
            return false;
        }
        if self.memory_hides_chat() {
            return crate::hub::dreams::live(self);
        }
        self.transcript_live()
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
        // Rune commits the view after every read_presented callback. These overlays
        // keep their glass mounted until close. Still check the initial claim and
        // the entire exit, when another surface can take the slot.
        let mounted = match self.appearance.blur.holder() {
            Some(crate::palette::view::PALETTE_GLASS) => {
                self.palette.open && self.palette.admission == Admission::Blur
            }
            Some(crate::scripts::GLASS) => self.scripts.dialog(),
            Some(crate::files::goto::GLASS) => self.files.goto.open,
            Some(crate::files::view::OPEN_IN_GLASS) => self.files.open_in_editors().is_some(),
            Some(crate::settings::view::SETTINGS_GLASS) => self.settings_sheet_visible(),
            Some(crate::git::actions_view::SHEET_GLASS) => self.visible_sheet().is_some(),
            Some(crate::captains::swarm::start::GLASS) => self.hub.batches.start.is_some(),
            _ => false,
        };
        if !mounted || self.onboarding.open {
            BlurSlot::poll(self, tx, |s: &mut State| &mut s.appearance.blur);
        }
        // A reduced mark stays visible in its resting pose without waking the window.
        let reduced = self.motion.reduced();
        let live = !reduced && tx.window_visible() && self.live();
        self.appearance.pacer.poll(live, now, tx) | self.appearance.prints.poll()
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
