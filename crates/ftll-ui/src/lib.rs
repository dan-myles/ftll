//! FTLL's interface: state, views and scenes, with no platform code.
//!
//! The hosts in `apps/` (desktop now; web and mobile later) only call [`run`]. Anything the UI needs
//! from a machine (files, git, terminals, agents) comes from `ftlld` through `ftll-client`, never
//! from the local filesystem, so a remote machine looks the same as this one.
//!
//! One folder per area, so work on one area stays out of the others:
//!
//! - [`app`]: the shell layout, the state and every user action.
//! - [`sidebar`]: projects, their threads, adding a project.
//! - [`thread`]: the selected thread's header and transcript.
//! - [`composer`]: the message field with Send and Stop.
//! - [`git`]: the right panel's Diff tab, the workspace and branch controls.
//! - [`offline`]: a message for a machine that is offline, and sending it when it's back.
//! - [`terminal`]: the right panel's Terminal tab: a thread's terminals, tabs and splits.
//! - [`theme`]: the design system from `ftll-design`, re-exported. [`appearance`]: what it keeps
//!   between frames.
//! - [`widgets`]: overlays any area can use: menu, toast, confirm.
//! - [`approvals`]: approval and question cards, the runtime mode picker, and their shortcuts.
//! - [`scenes`]: named states for headless snapshots.

pub mod app;
pub mod appearance;
pub mod approvals;
pub mod chrome;
pub mod composer;
pub mod copy;
pub mod git;
pub mod offline;
pub mod panel;
pub mod scenes;
pub mod settings;
pub mod sidebar;
pub mod terminal;
pub mod theme;
pub mod thread;
pub mod widgets;

use std::sync::Arc;

use ftll_client::{Client, ClientConfig};
use rune::{App, AppSpec};

pub use app::{State, view};

pub const APP_NAME: &str = "FTLL";

/// How the app's window looks: an L of chrome (the rail turning into the top bar) holding the
/// sidebar panel, over its dithered backdrop, and the main column inset (docs/DESIGN.md §17).
pub const APP_LOOK: ftll_design::window::WindowLook = ftll_design::window::WindowLook {
    translucent: false,
    frame: ftll_design::window::Frame::L,
    glass: ftll_design::theme::wallpaper::Glass::Solid,
    emulate: None,
    backdrop: Some(ftll_design::theme::backdrop::WINNER),
    frost: ftll_design::theme::backdrop::FROST,
    inset: ftll_design::window::Inset::Shared,
    chrome: ftll_design::window::ChromeMaterial::Solid,
    title: ftll_design::window::TitlePlace::Bar,
};

/// The app's first state: its look, and nothing else yet.
fn initial() -> State {
    let mut s = State::default();
    s.appearance.look = APP_LOOK;
    s
}

/// Opens the app and connects it with `config` once the window is up. Headless runs
/// (`--snap out.png --scene NAME`) never connect: they draw the scene.
pub fn run(config: ClientConfig) {
    let app = App::new(AppSpec {
        scenes: scenes::SCENES,
        fonts: ftll_design::window::FONTS,
        families: ftll_design::window::FAMILIES,
        // Transcript
        setup: Some(|s: &mut State, waker| {
            s.transcript.set_image_cache(rune::ImageCache::new(waker.clone()));
            // terminal: wakes the app when a terminal has something new to draw.
            s.terminal.set_waker(waker.clone());
            // git: wakes the app when a large diff arrives.
            s.git.set_waker(waker);
        }),
        on_key: Some(app::on_key),
        poll: Some(app::poll),
        ..AppSpec::new(APP_NAME, (1180.0, 760.0), initial, view)
    });
    let app = ftll_design::window::apply(app, APP_LOOK);
    let handle = app.handle();
    let mut config = Some(config);
    app.on_ready(move |_| {
        let Some(config) = config.take() else { return };
        let updates = handle.clone();
        let started = Client::start(config, move |update| {
            updates.update(move |s: &mut State, tx| {
                s.apply(update);
                // Approvals: a card that came in waiting rises in.
                if s.approvals.take_arrival() {
                    tx.animated();
                }
            });
        });
        handle.update(move |s: &mut State, _| match started {
            Ok(client) => s.outbox = Some(Arc::new(client)),
            Err(error) => s.notice = Some(format!("Could not connect to this machine: {error}")),
        });
    })
    .run();
}

#[cfg(test)]
mod tests;
