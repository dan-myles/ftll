//! Dogfood follow-ups (F3): who can reach the commander (this Mac only, the LAN, the tailnet),
//! in Settings, Machines and in onboarding's "Add another machine".
//!
//! - Read with `machine.network`, changed with `machine.reach`; the commander rebinds at once
//!   and keeps the choice. Nothing shows as chosen until the commander says it listens there.
//! - When the command line chose (`--listen`), the control shows where it listens and why it
//!   can't change here, and takes no presses.
//! - Answers are bound to the request that asked; one change at a time.

use crate::i18n::Translate;
use ftll_client::Update;
use ftll_protocol::machine::{self, Reach as Choice};
use ftll_protocol::{Command, Reply, RequestId};
use rune::{El, col, row};

use crate::app::State;
use crate::theme::parts;
use crate::theme::{Status, Theme, space, text};

/// What the app knows of who can reach the commander.
#[derive(Debug, Default)]
pub struct Reach {
    /// The commander's network, as it last said.
    pub network: Option<machine::Network>,
    /// The read out now.
    reading: Option<RequestId>,
    /// The change out now, and what it asked for.
    pub setting: Option<(RequestId, Choice)>,
    /// Why the last change didn't happen, in a sentence.
    pub error: Option<String>,
}

impl Reach {
    /// Who can reach it now, once the commander said.
    pub fn now(&self) -> Option<Choice> {
        self.network.as_ref()?.reach
    }

    /// Whether another machine can reach the commander: the LAN or the tailnet, or an address
    /// of its own (`--listen ADDR`).
    pub fn outside(&self) -> bool {
        self.network
            .as_ref()
            .is_some_and(|n| n.reach.map_or(n.reach_fixed.is_some(), Choice::outside))
    }
}

/// The segments, in order.
const NAMES: [&str; 3] = ["This Mac only", "LAN", "Tailscale"];

fn index(choice: Choice) -> usize {
    match choice {
        Choice::ThisMachine => 0,
        Choice::Lan => 1,
        Choice::Tailnet => 2,
    }
}

/// What a choice means, in a sentence.
pub fn about(choice: Choice) -> &'static str {
    match choice {
        Choice::ThisMachine => "Only apps on this Mac connect. Other machines can't reach the commander.",
        Choice::Lan => "Machines on this network connect, encrypted, once they're paired.",
        Choice::Tailnet => {
            "Machines on your tailnet connect from anywhere, once they're paired. Tailscale must be up."
        }
    }
}

impl State {
    /// Asks the commander who can reach it.
    pub fn read_reach(&mut self) {
        if self.machines.reach.reading.is_some() {
            return;
        }
        self.machines.reach.reading = self.send(Command::Machine(machine::Command::Network));
    }

    /// Lets `choice` reach the commander. One change at a time; none where the command line chose.
    pub fn set_reach(&mut self, choice: Choice) {
        let r = &self.machines.reach;
        if r.setting.is_some()
            || r.network.as_ref().is_some_and(|n| n.reach_fixed.is_some())
            || r.now() == Some(choice)
        {
            return;
        }
        self.machines.reach.error = None;
        let request = self.send(Command::Machine(machine::Command::Reach { reach: choice }));
        self.machines.reach.setting = request.map(|id| (id, choice));
    }

    /// Answers to the read and the change.
    pub(crate) fn reach_update(&mut self, update: &Update) {
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let r = &mut self.machines.reach;
        if r.reading.as_ref() == Some(request) {
            r.reading = None;
            if let Ok(Reply::Network { network }) = outcome {
                r.network = Some(network.clone());
            }
            return;
        }
        if r.setting.as_ref().map(|(id, _)| id) != Some(request) {
            return;
        }
        r.setting = None;
        match outcome {
            Ok(Reply::Network { network }) => {
                r.network = Some(network.clone());
                r.error = None;
                // A pairing link names where the commander was: make one for where it is now,
                // or none when other machines can't reach it.
                if self.onboarding.pairing.is_some() || self.onboarding.pairing_ask.busy() {
                    self.onboarding.pairing = None;
                    self.onboarding.pairing_ask = Default::default();
                    if self.machines.reach.outside() {
                        self.add_machine();
                    }
                }
            }
            Ok(_) => {}
            Err(error) => r.error = Some(error.message.clone()),
        }
    }
}

/// The control: three segments, what the chosen one means, and why it can't change or didn't.
pub fn control(s: &State, th: &Theme) -> El {
    let r = &s.machines.reach;
    let fixed = r.network.as_ref().and_then(|n| n.reach_fixed.clone());
    let shown = r.setting.as_ref().map(|(_, c)| *c).or(r.now());
    let segments = match (&fixed, shown) {
        (None, Some(choice)) => parts::segmented_on(
            th,
            "reach",
            &NAMES.map(|v| th.tr(v)),
            index(choice),
            |s: &mut State, i| s.set_reach(Choice::ALL[i]),
        ),
        (_, choice) => parts::segmented(
            th,
            "reach",
            &NAMES.map(|v| th.tr(v)),
            choice.map_or(usize::MAX, index),
        ),
    };
    let line = match (&r.setting, &fixed, shown) {
        (Some(_), _, _) => th.tr("Changing where the commander listens.").to_owned(),
        (None, Some(why), _) => why.clone(),
        (None, None, Some(choice)) => th.tr(about(choice)).to_owned(),
        (None, None, None) => th.tr("Asking the commander where it listens.").to_owned(),
    };
    col()
        .key("reach-control")
        .w_full()
        .gap(space::X2)
        .child(row().child(segments))
        .child(text::para(th, line, text::UI).color(th.ink3))
        .children(r.error.as_ref().map(|error| {
            row()
                .key("reach-error")
                .w_full()
                .gap(space::X2)
                .child(parts::mark(th, Status::Failed))
                .child(
                    text::para(th, error.clone(), text::UI)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
                )
        }))
}
