//! Syntax colours, derived from the status and ink roles so code never brings a new hue.

use rune::Color;

use super::{Theme, mix};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Syntax {
    pub comment: Color,
    pub string: Color,
    pub keyword: Color,
    pub number: Color,
    pub type_: Color,
    pub plain: Color,
}

pub fn syntax(th: &Theme) -> Syntax {
    Syntax {
        comment: th.ink3,
        string: mix(th.ok, th.ink, 0.6),
        keyword: th.ink,
        number: mix(th.signal, th.ink2, 0.5),
        type_: mix(th.live, th.ink, 0.6),
        plain: th.ink2,
    }
}

pub(super) fn roles(th: &Theme) -> Vec<(&'static str, Color)> {
    let s = syntax(th);
    vec![
        ("syntax.string", s.string),
        ("syntax.number", s.number),
        ("syntax.type", s.type_),
    ]
}
