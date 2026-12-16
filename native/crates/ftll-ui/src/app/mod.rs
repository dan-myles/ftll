//! The app shell: the window as one flat plane, the sidebar flush left with the FTLL mark and its
//! trail, the selected thread beside it, and the connection banner.

mod state;

pub use state::State;

use rune::{Cx, El, KeyEvent, Tx, col, row};

use crate::i18n::Translate;
use crate::theme::{self, Status, Theme, glass, motion, parts, space, text};
use crate::{approvals, sidebar, thread};

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let th = s.theme(cx);
    s.motion.set_reduced(th.reduced_motion);
    ftll_design::theme::install(&th, cx);
    let window = cx.window_size();
    // Onboarding: shown instead of the app until it is done or left.
    if s.onboarding.open {
        return crate::onboarding::view(s, &th, window);
    }
    let column = col().key("main-column").grow(1.0).shrink().w(0.0).h_full();
    // Motion (A1): the build where the side panel docks or undocks reflows the conversation to
    // its new width at once, a deliberate cut, while the panel slides (git::panel::view).
    let column = if crate::git::panel::docking_changed(s, window.0) {
        column
            .instant_changes()
            .motion_intent(rune::MotionIntent::STEP | rune::MotionIntent::CUT)
    } else {
        column
    };
    let column = column
        .children(banner(s, &th))
        // Approvals: a project's config waits for the user's trust choice.
        .children(approvals::trust_card(s, &th))
        // Fleet UI: the Machines screen takes the main column while it shows.
        // Motion (A1): a screen taking the column fades in; the one it replaces goes at once.
        .child(theme::motion::screen(if s.sidebar.settings {
            // Settings and providers: so does Settings.
            crate::settings::view(s, &th)
        } else if s.machines.open {
            crate::machines::view::view(s, &th, window)
        } else if s.feedback.open {
            // Issues agents file (I1): their screen, from the rail.
            crate::feedback::view::view(s, &th, window.0 - s.side_width())
        } else if s.swarms.open {
            // Swarms on the rail (B1): every swarm, and how to start one.
            crate::swarms::view::view(s, &th)
        } else if s.pulls.open.is_some() {
            // Pull requests (N3): a project's pull requests.
            crate::pulls::view::view(s, &th)
        } else if s.hub.automations.open {
            // Automations: their screen, from a swarm's page or ⌘K.
            crate::hub::automation::view::view(s, &th)
        } else if s.hub.open.is_some() {
            // Hub core: a swarm's page, its overview beside its orchestrator's chat.
            crate::hub::view(s, &th, window)
        } else if s.queue.open.is_some() {
            // Outbox and the decision queue: the open decision, or the catch-up brief.
            crate::queue::view::page(s, &th)
        } else if s.chief_selected() {
            crate::chief::view::conversation(s, &th, window)
        } else {
            thread::view(s, &th, window)
        }));
    // git and design: the right panel beside the main column.
    let main = row()
        .key("main-row")
        .grow(1.0)
        .shrink()
        .w(0.0)
        .h_full()
        .child(column)
        .children(crate::panel::view(s, &th, window));
    // While the palette is open it holds the blur, and every other transient surface draws
    // solid under it (Q2): one frosted over its rows would blur again each frame they change.
    let under = &th.solid(s.palette.open);
    // Sidebar & thread management
    let mut overlays = sidebar::overlays(s, under);
    overlays.extend(crate::pulls::view::swarm_menu(s, under));
    overlays.extend(crate::feedback::view::sort_menu(s, under));
    overlays.extend(crate::settings::view::overlay(s, under));
    // Fleet UI
    overlays.push(crate::machines::dialogs::view(s, under));
    overlays.extend(crate::git::workspace::overlays(s, under, window));
    // Git actions
    overlays.extend(crate::git::actions_view::overlays(s, under));
    // Projects and scripts: the scripts menu, the clone dialog and the restore confirmation.
    overlays.extend(crate::scripts::view::overlays(s, under, window));
    // Named swarms (H7): the create sheet.
    overlays.push(crate::chief::view::pause(s, under));
    overlays.push(crate::captains::create::overlay(s, under));
    // Batches (H10): the start sheet.
    overlays.push(crate::captains::swarm::start::overlay(s, under));
    // Organize (N1): the custom snooze dialog.
    overlays.push(crate::organize::view::overlay(s, under));
    // New and publish (N1): New project and Publish.
    overlays.extend(crate::create::view::overlays(s, under));
    // Palette, keys and notifications: quit-hold's hint, and the palette over everything.
    overlays.extend(crate::keys::quit::hint(s, under));
    // Files panel: the Open in menu and Go to file.
    overlays.extend(crate::files::view::overlays(s, under, window));
    // N2: the Quote toolbar over a settled transcript selection.
    overlays.extend(thread::quote::overlay(s, under, cx));
    overlays.push(crate::palette::view::view(s, &th, window));
    // The L frame (v4): the rail and the top bar one L of chrome, the sidebar panel and the main
    // row inset in it.
    if s.appearance.look.frame == ftll_design::window::Frame::L {
        let rail_th = if s.appearance.look.chrome == ftll_design::window::ChromeMaterial::Frost {
            th.on_glass()
        } else {
            th
        };
        let (backdrop, wash) = s.sidebar_print(&th, window.1);
        return parts::l_frame(
            &th,
            s.appearance.look,
            window,
            parts::LFrame {
                bar: crate::chrome::bar(s, &th, window),
                rail: sidebar::rail_chrome(s, &rail_th),
                backdrop,
                side: sidebar::panel(s, &th, wash),
                main,
                overlays,
            },
        )
        .on_window_focus(window_focus)
        // Approvals: the waiting card's keys come before the focused control's.
        .on_key_preview(approvals::on_key);
    }
    // Sidebar & thread management: with the sidebar closed, the open threads are tabs across a
    // glass titlebar over the main row.
    let main = match sidebar::tabs::strip(s, &th, window) {
        Some(strip) => col()
            .key("main-stack")
            .grow(1.0)
            .shrink()
            .w(0.0)
            .h_full()
            .child(strip)
            .child(main.w_full().h(0.0).grow(1.0).fill(th.base)),
        None => main,
    };
    parts::window_with(
        &th,
        s.appearance.look,
        window,
        sidebar::INNER,
        sidebar::view(s, &th),
        main,
        overlays,
    )
    // git: the app regaining focus reads the thread's status again.
    .on_window_focus(window_focus)
    // Approvals: the waiting card's keys come before the focused control's.
    .on_key_preview(approvals::on_key)
}

/// The window comes to the front or leaves it.
fn window_focus(s: &mut State, focused: bool, _: &mut Tx) {
    // git: the app regaining focus reads the thread's status again.
    if focused {
        s.git_focused();
    }
    // Palette, keys and notifications: the open thread notifies while the window is behind.
    s.notify.background = !focused;
}

/// App-wide keys the focused control didn't use.
pub fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    // git: the diff panel, its find, the branch picker and the bar's menus; first, so an open
    // picker gets its arrows.
    // Onboarding: while it is open, its keys and nothing else of the app's.
    if s.onboarding.open {
        return crate::onboarding::on_key(s, key, tx);
    }
    crate::chief::view::escape(s, key) || crate::settings::on_key(s, key, tx)
        // Projects and scripts: Escape closes the scripts menu or its dialogs.
        || crate::scripts::view::on_key(s, key, tx)
        // Named swarms (H7): Escape closes the create sheet.
        || crate::captains::create::on_key(s, key, tx)
        // Batches (H10): Escape closes the start sheet.
        || crate::captains::swarm::start::on_key(s, key, tx)
        // Organize (N1): Escape closes its dialog.
        || crate::organize::view::on_key(s, key, tx)
        // New and publish (N1)
        || crate::create::view::on_key(s, key, tx)
        // Fleet UI: the open dialog's keys.
        || crate::machines::dialogs::on_key(s, key, tx)
        || crate::git::on_key(s, key, tx)
        // Files panel: Go to file's list, and saving or leaving an edit.
        || crate::files::on_key(s, key, tx)
        // Approvals: the open card's keys (↵ allows once, ⇧↵ always, esc denies), then the mode
        // picker's.
        || crate::approvals::on_key(s, key, tx)
        // Palette, keys and notifications: every bound action, from the one registry.
        || crate::keys::on_key(s, key, tx)
        // Outbox and the decision queue: a decision's number keys, and esc.
        || crate::queue::on_key(s, key, tx)
        // Agents' visuals (V1): escape closes the expanded visual.
        || crate::visual::on_key(s, key)
        // Transcript: escape closes find and the zoomed image.
        || thread::on_key(s, key, tx)
}

/// Runs at the start of every frame with the app clock in seconds. True when state changed.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    // Sidebar & thread management
    let contact = crate::home::poll(s, now, tx);
    let sidebar = sidebar::poll(s, now, tx);
    // Transcript: finished image decodes.
    let thread = thread::poll(s, now, tx);
    // Motion (A1): a scene's feed, before the pacer reads whether it lives.
    let scripted = crate::motion::poll(s, now, tx);
    // Restyle: the live dither's 12 fps step and the transient blur.
    let motion = s.poll_motion(now, tx);
    // git: a large diff fetched on a lane, and reloads queued by the stream.
    let git = s.git_poll(tx);
    // terminal: lists to load, screens with new output.
    let terminal = crate::terminal::poll(s, tx);
    // Build hosts and device mirrors (F1): mirrors on screen, and their newest pictures.
    let mirrors = crate::fleet::watch::poll(s);
    // Baku (B1): the 3D tab's scene, while it is on screen.
    let scene = crate::three_d::poll(s, tx);
    // The fleet map (V2): its traffic followed while it shows, and its clock while it flows.
    let map = crate::fleet::map::poll(s, now, tx);
    // Discard stale message hits before the palette builds rows for a different query.
    let search = crate::search::poll(s, tx);
    // Palette, keys and notifications: the palette's rows, quit-hold's hint, the menu bar.
    let palette = crate::palette::poll(s);
    let keys = crate::keys::poll(s, now, tx);
    // Onboarding: its live dither, and a machine joining.
    let onboarding = s.onboarding_poll(now, tx);
    // Settings and providers: a theme chosen in Settings.
    let settings = crate::settings::poll(s, now, tx);
    // BYOK (K1): the account list again while a login or a machine's copy is on its way.
    s.accounts_poll(now, tx);
    // Files panel: the tab's loads, Go to file's query, finished highlights.
    let files = crate::files::poll(s, tx) | crate::panel::poll(s);
    // Outbox and the decision queue: you're here, which the commander's catch-up brief needs.
    s.queue_presence(now);
    // Automations: the editor's schedule, in the commander's words.
    let automations = crate::hub::automation::poll(s);
    // Agents' visuals (V1): renders to ask for, blobs to decode, saves and opens.
    let visuals = crate::visual::poll(s, tx);
    // Artifacts (H5): pictures to ask for and decode, and a browser link to open.
    let artifacts = crate::hub::artifacts::poll(s, tx);
    // Projects and scripts: the open thread's scripts and running clones, asked while live.
    let scripts = crate::scripts::poll(s, now, tx);
    s.poll_badge();
    // N2: announcements to say, and the window's title.
    crate::a11y::poll(s, tx);
    // N2: dictation to start, a reading that ended.
    let speech = crate::speech::poll(s, now, tx);
    // Deep links (N1): a linked thread, once the commander's threads are here.
    let links = s.links_poll();
    // N2: a prompt link's new thread, started once the projects are here.
    let prompt_link = s.prompt_poll();
    let windows = s.poll_windows();
    // The project list can arrive after the link. Give the resulting machine
    // picker the same entrance as one opened from New thread.
    if prompt_link && s.machines.picker.is_some() {
        tx.animated();
    }
    // Self-update (U6): a failed fetch, or the new app opening.
    let app_update = crate::app_update::poll(s, tx);
    contact
        || links
        || windows
        || app_update
        || visuals
        || speech
        || prompt_link
        || artifacts
        || sidebar
        || thread
        || scripted
        || motion
        || git
        || terminal
        || mirrors
        || scene
        || map
        || palette
        || keys
        || onboarding
        || settings
        || files
        || automations
        || search
        || scripts
}

/// One line about the connection or the last failure, when there is something to say.
fn banner(s: &State, th: &Theme) -> Option<El> {
    // On a cold launch the home page carries the connection state and update action.
    let first_contact =
        s.store.shell.seq.is_none() && s.selected.is_none() && !s.sidebar.settings && !s.machines.open;
    if !first_contact && let Some(offer) = crate::app_update::offer(s, th) {
        return Some(
            offer
                .px(space::X5)
                .py(space::X3)
                .border_sides(glass::BOTTOM, th.line),
        );
    }
    // Connection lamp (O2): "Back" for a moment once the link returns.
    if crate::connection::phase(s) == crate::connection::Phase::Back
        && let Some((status, words)) = crate::connection::strip_words(s, th)
    {
        return Some(
            motion::unfold(row())
                .key("banner")
                .w_full()
                .min_h(theme::size::BAR)
                .px(space::X5)
                .py(space::X2)
                .gap(space::X2)
                .center_y()
                .border_sides(glass::BOTTOM, th.line)
                .child(parts::mark(th, status))
                .child(
                    motion::words(th, text::para(th, words, text::UI))
                        .key("connection-back")
                        .color(th.ink2),
                ),
        );
    }
    if let Some(name) = s.disconnected_commander() {
        if first_contact {
            return None;
        }
        // Connection lamp (O2): reconnecting with its count, or offline and what still works.
        let (status, message) = crate::connection::strip_words(s, th).unwrap_or_else(|| {
            (
                Status::Offline,
                localized!(
                    th,
                    "Can’t reach {name}. FTLL will keep trying.",
                    "No se puede conectar con {name}. FTLL seguirá intentándolo."
                ),
            )
        });
        return Some(
            motion::unfold(col())
                .key("banner")
                .w_full()
                .border_sides(glass::BOTTOM, th.line)
                .px(space::X5)
                .py(space::X2)
                .gap(space::X2)
                .child(
                    motion::words(th, row().key(format!("connection-state.{status:?}")))
                        .w_full()
                        .center_y()
                        .gap(space::X2)
                        // Connection lamp (O2): a reconnect is work under way: the thinking
                        // strip steps; offline is the dotted mark, still.
                        .child(if status == Status::Running {
                            parts::thinking(
                                th,
                                crate::theme::dither::id::HOST,
                                s.appearance.pacer.tick(),
                                th.ink3,
                            )
                        } else {
                            parts::mark(th, status)
                        })
                        .child(
                            text::para(th, message, text::UI)
                                .key("connection-strip")
                                .color(th.ink)
                                .grow(1.0)
                                .shrink()
                                .wrap_anywhere(),
                        )
                        .child(
                            thread::items::details_button(th, "connection-details", s.offline.details)
                                .on_press(|s: &mut State| s.offline.details = !s.offline.details),
                        )
                        .child(
                            theme::button(th, "retry-connection", th.tr("Try again"), parts::Tone::Secondary)
                                .on_press(|s: &mut State| {
                                    if s.offline.reason.is_some()
                                        && let Some(outbox) = &s.outbox
                                    {
                                        outbox.reconnect();
                                    }
                                }),
                        ),
                )
                .children(
                    s.offline
                        .reason
                        .as_ref()
                        .filter(|_| s.offline.details)
                        .map(|reason| {
                            motion::unfold(
                                text::para(th, reason.clone(), text::CODE)
                                    .key("connection-error")
                                    .color(th.ink2)
                                    .wrap_anywhere()
                                    .selectable(true),
                            )
                        }),
                ),
        );
    }
    let message = match (&s.sidebar.title_error, &s.notice, &s.store.last_error) {
        // Commander: a message for an offline machine, with its one action.
        _ if s.offline.unsent.is_some() => return crate::offline::banner(s, th),
        (Some((_, why)), _, _) => localized!(th, "Title unchanged. {why}", "El título no cambió. {why}"),
        (_, Some(notice), _) => notice.clone(),
        // Approvals: the trust card says it already.
        (_, _, Some(_)) if s.approvals.trust.is_some() => return None,
        (_, _, Some(error)) => error.clone(),
        _ => {
            let (machine, repo) = crate::machines::picker::preparing(s)?;
            let name = crate::machines::name_of(s, machine);
            return Some(
                row()
                    .key("preparing-checkout")
                    .role("status")
                    .w_full()
                    .min_h(theme::size::BAR)
                    .px(space::X5)
                    .gap(space::X2)
                    .center_y()
                    .child(parts::mark(th, Status::Running))
                    .child(
                        text::clipped(
                            th,
                            localized!(th, "Preparing {repo} on {name}", "Preparando {repo} en {name}"),
                            text::UI,
                        )
                        .color(th.ink2),
                    ),
            );
        }
    };
    Some(
        row()
            .key("banner")
            .w_full()
            .min_h(theme::size::BAR)
            .px(space::X5)
            .py(space::X2)
            .gap(space::X3)
            .center_y()
            .border_sides(glass::BOTTOM, th.line)
            .child(parts::mark(th, Status::Failed))
            .child(
                text::para(th, message, text::UI)
                    .color(th.ink)
                    .grow(1.0)
                    .shrink()
                    .wrap_anywhere(),
            )
            .children(s.sidebar.title_error.as_ref().map(|(thread, _)| {
                let thread = thread.clone();
                row()
                    .gap(space::X2)
                    .child(
                        theme::button(
                            th,
                            "title-text-model",
                            th.tr("Text model"),
                            parts::Tone::Secondary,
                        )
                        .on_press(move |s: &mut State| {
                            s.sidebar.title_error = None;
                            s.open_text_model(&thread);
                        }),
                    )
                    .child(
                        theme::button(th, "dismiss-title-error", th.tr("Dismiss"), parts::Tone::Quiet)
                            .on_press(|s: &mut State| s.sidebar.title_error = None),
                    )
            })),
    )
}
