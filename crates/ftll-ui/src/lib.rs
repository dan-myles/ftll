//! FTLL's interface: state, views and scenes, with no platform code.
//!
//! The hosts in `apps/` (desktop now; web and mobile later) only call [`run`]. Anything the UI needs
//! from a machine (files, git, terminals, agents) comes from `ftlld` through `ftll-protocol`, never
//! from the local filesystem, so a remote machine looks the same as this one.

use rune::tok::{self, Theme, radius, type_};
use rune::{AppSpec, Cx, El, col, el, row, text};

pub const APP_NAME: &str = "FTLL";

/// One machine running `ftlld`, as the UI sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Machine {
    pub name: String,
    pub connected: bool,
}

#[derive(Debug, Default)]
pub struct State {
    pub machines: Vec<Machine>,
    pub selected: Option<usize>,
}

pub fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    row()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(sidebar(s, t))
        .child(main(s, t))
}

fn sidebar(s: &State, t: Theme) -> El {
    let mut list = col().key("machines").gap(2.0);
    for (i, machine) in s.machines.iter().enumerate() {
        let selected = s.selected == Some(i);
        let dot = el().size(8.0, 8.0).radius(4.0).fill(if machine.connected {
            tok::accent(0, true)
        } else {
            t.control_off
        });
        let name = text(machine.name.clone()).font(type_::BODY).color(t.text);
        list = list.child(
            row()
                .key(format!("machine-{i}"))
                .role("button")
                .label(machine.name.clone())
                .focusable(true)
                .h(32.0)
                .px(10.0)
                .gap(10.0)
                .center_y()
                .radius(radius::SM)
                .fill(if selected { t.card } else { t.bg })
                .on_press(move |s: &mut State| s.selected = Some(i))
                .child(dot)
                .child(name),
        );
    }
    col()
        .key("sidebar")
        .w(240.0)
        .h_full()
        .padding(16.0)
        .gap(12.0)
        .child(text("Machines").font(type_::LABEL).color(t.text_secondary))
        .child(list)
}

fn main(s: &State, t: Theme) -> El {
    let (title, detail) = match s.selected.and_then(|i| s.machines.get(i)) {
        Some(m) if m.connected => (m.name.clone(), "No threads yet.".to_string()),
        Some(m) => (
            m.name.clone(),
            "Not connected. Start ftlld on that machine.".to_string(),
        ),
        None if s.machines.is_empty() => (
            APP_NAME.to_string(),
            "No machines yet. Run `cargo daemon` to start ftlld here.".to_string(),
        ),
        None => (APP_NAME.to_string(), "Pick a machine.".to_string()),
    };
    col()
        .key("main")
        .grow(1.0)
        .h_full()
        .center()
        .gap(8.0)
        .child(text(title).key("title").font(type_::TITLE).color(t.text))
        .child(
            text(detail)
                .key("detail")
                .font(type_::BODY)
                .color(t.text_secondary),
        )
}

fn demo(s: &mut State) {
    s.machines = vec![
        Machine {
            name: "This Mac".into(),
            connected: true,
        },
        Machine {
            name: "Desktop".into(),
            connected: true,
        },
        Machine {
            name: "VPS".into(),
            connected: false,
        },
    ];
    s.selected = Some(0);
}

/// Opens the app. `--snap out.png --scene demo` renders it headless instead.
pub fn run() {
    rune::run(AppSpec::<State> {
        scenes: &[("demo", demo)],
        ..AppSpec::new(APP_NAME, (1100.0, 720.0), State::default, view)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn runtime(state: State) -> Runtime<State> {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(state, view, (1100.0, 720.0), env);
        rt.frame(0.0);
        rt
    }

    #[test]
    fn pressing_a_machine_selects_it() {
        let mut state = State::default();
        demo(&mut state);
        let mut rt = runtime(state);

        let (x, y) = rt.find("machine-2").expect("the VPS row is drawn");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.selected, Some(2));
    }

    #[test]
    fn an_empty_app_draws_its_title() {
        let rt = runtime(State::default());
        assert!(rt.find("title").is_some());
    }
}
