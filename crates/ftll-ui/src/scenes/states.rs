//! The commander has not sent a project list yet.
use super::*;

pub fn connecting(s: &mut State) {
    s.apply(Update::Connected {
        machine: "studio".into(),
        log: "log_studio".into(),
    });
}

pub fn unavailable(s: &mut State) {
    connecting(s);
    s.machines.commander_route = Some("Tailscale · studio.tail1234.ts.net:7420".into());
    s.first_contact = crate::home::FirstContact::Unreachable;
}
