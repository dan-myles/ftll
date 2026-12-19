//! The title bar keeps history and New thread over navigation. Tabs replace
//! the thread title when the sidebar closes.

use crate::i18n::Translate;
use rune::{El, el, row};

use crate::app::State;
use crate::sidebar::{TOGGLE_X, tabs, toggle};
use crate::theme::{Theme, icon, motion, parts, size, space, text};

/// The bar, `window` points big.
pub fn bar(s: &State, th: &Theme, window: (f32, f32)) -> El {
    // Issues agents file (I1): their screen shows ahead of the screens after it.
    let issues = s.feedback.open && !s.machines.open && !s.sidebar.settings;
    // Swarms on the rail (B1): their screen hides the thread's title too.
    let swarms = s.swarms.open && !s.machines.open && !s.sidebar.settings && !issues;
    let back = parts::icon_button(th, &icon::CHEVRON_LEFT, th.tr("Back"))
        .key("history-back")
        .disabled(s.sidebar.back.is_empty() && !s.projects_visible())
        .on_press(State::go_back);
    let forward = parts::icon_button(th, &icon::CHEVRON_RIGHT, th.tr("Forward"))
        .key("history-forward")
        .disabled(s.sidebar.forward.is_empty())
        .on_press(State::go_forward);
    // When the tabs already need to scroll, leave the compact toggle beside
    // history so the trailing key does not take another tab's title away.
    let tabs_width = (tabs::TAB_WIDTH + space::X1) * s.sidebar.tabs.len() as f32;
    let show_key =
        s.sidebar.show_tabs() && tabs_width + TOGGLE_X + 3. * size::CONTROL + tabs::TAB_WIDTH <= window.0;
    let left = row()
        .key("bar-left")
        .h_full()
        .gap(space::X1)
        .center_y()
        .child(el().w(TOGGLE_X - space::X1).h_full())
        .child(if show_key {
            el().w(size::CONTROL)
        } else {
            toggle(th, s.sidebar.hidden())
        })
        .child(back)
        .child(forward);
    let open_width = parts::l_side_width(s.appearance.look, !s.sidebar.hidden());
    let mut bar = row()
        .key("top-bar")
        .window_drag()
        .w_full()
        .h(parts::L_BAR)
        .center_y();
    if s.sidebar.show_tabs() {
        // Closed: the tabs run from past the cluster, then the main column's own buttons.
        bar = bar
            .child(left)
            .child(motion::replace(tabs::tab_row(s, th)).grow(1.0).shrink().w(0.0))
            .children(show_key.then(|| {
                motion::replace(
                    parts::Button::new(th.tr("Show sidebar"))
                        .build(th)
                        .key("sidebar-toggle")
                        .mr(space::X3)
                        .children(
                            s.keys
                                .label("sidebar.toggle")
                                .map(|hint| text::line(th, hint, text::FIGURE).color(th.ink2)),
                        )
                        .on_press_tx(|s: &mut State, tx: &mut rune::Tx| {
                            s.toggle_sidebar();
                            if s.thread().is_some() {
                                tx.focus("composer-input", false);
                            }
                        }),
                )
            }));
    } else {
        // Open: the cluster spans the rail and the sidebar; the title row sits over the main
        // column, its left edge on the column's.
        bar = if s.sidebar.hidden() {
            bar.child(left)
        } else {
            bar.child(
                left.w(open_width)
                    .child(motion::appear(
                        el().key("bar-rule")
                            .pin(None, Some(0.), Some(0.), Some(0.))
                            .w(1.)
                            .fill(th.line),
                    ))
                    .child(el().grow(1.0))
                    .child(
                        parts::icon_button(th, &icon::SQUARE_PEN, th.tr("New thread"))
                            .key("brand-new-thread")
                            .mr(space::X3)
                            .on_press(|s: &mut State| s.new_thread_here()),
                    ),
            )
        };
        // Swap the ink at full contrast while the sidebar moves. A fade through
        // the bar background would blink where a tab and the title share a line.
        let titles = row()
            .key("bar-titles")
            .h_full()
            .grow(1.)
            .shrink()
            .w(0.)
            .center_y()
            // Fleet UI: the Machines screen's own title row.
            .children(
                (s.machines.open && !s.sidebar.settings)
                    .then(|| crate::machines::view::bar_title(s, th).grow(1.0).shrink().w(0.0)),
            )
            // Issues agents file (I1): their screen's own title row.
            .children(issues.then(|| crate::feedback::view::bar_title(s, th).grow(1.0).shrink().w(0.0)))
            // Swarms on the rail (B1): so does theirs.
            .children(swarms.then(|| crate::swarms::view::bar_title(s, th).grow(1.0).shrink().w(0.0)))
            // Pull requests (N3): their screen's own title row.
            .children(
                (s.pulls.open.is_some() && !s.machines.open && !s.sidebar.settings && !issues)
                    .then(|| crate::pulls::view::bar_title(s, th).grow(1.0).shrink().w(0.0)),
            )
            // Hub core: a swarm's page has its own title row, its state matching the page's.
            .children(
                (!s.machines.open
                    && !s.sidebar.settings
                    && !issues
                    && !s.hub.automations.open
                    && s.pulls.open.is_none()
                    && s.hub.open.is_some())
                .then(|| crate::hub::bar_title(s, th).grow(1.0).shrink().w(0.0)),
            )
            // Automations: so does their screen.
            .children(
                (!s.machines.open && !s.sidebar.settings && !issues && s.hub.automations.open).then(|| {
                    crate::hub::automation::view::bar_title(s, th)
                        .grow(1.0)
                        .shrink()
                        .w(0.0)
                }),
            )
            // Settings and providers
            .children(
                s.sidebar
                    .settings
                    .then(|| crate::settings::view::bar_title(s, th).grow(1.0).shrink().w(0.0)),
            )
            // Outbox and the decision queue: the Inbox's title over a decision.
            .children(
                (crate::queue::view::showing(s) && !issues && !swarms)
                    .then(|| crate::queue::view::bar_title(s, th).grow(1.0).shrink().w(0.0)),
            )
            .children(
                (!s.machines.open
                    && !s.sidebar.settings
                    && !issues
                    && !swarms
                    && s.pulls.open.is_none()
                    && s.hub.open.is_none()
                    && !s.hub.automations.open
                    && !crate::queue::view::showing(s)
                    && crate::thread::header_in_bar(s))
                .then(|| {
                    let title = if s.projects_visible() {
                        motion::screen(
                            row()
                                .key("bar-projects")
                                .px(space::X5)
                                .center_y()
                                .child(text::line(th, th.tr("Projects"), text::BAR_TITLE).color(th.ink)),
                        )
                    } else if s.chief_selected() {
                        crate::chief::view::header(s, th, window)
                    } else if s.selected.is_none() {
                        motion::screen(row().key("bar-home").px(space::X5).center_y().child(
                            text::line(th, localized!(th, "Home", "Inicio"), text::BAR_TITLE).color(th.ink),
                        ))
                    } else {
                        motion::cut(crate::thread::header(s, th, window, true))
                    };
                    title.grow(1.0).shrink().w(0.0)
                }),
            );
        bar = bar.child(motion::cut(titles));
    }
    bar.min_w(size::RAIL)
}
