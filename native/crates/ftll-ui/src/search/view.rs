//! The shared query field and headings, and the two lines of a sidebar result.

use crate::theme::font;
use ftll_protocol::{SearchField, SearchHit};
use rune::{El, Span, TextStyle, col, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Theme, icon, motion, text};
use ftll_design::theme::brand;

pub(crate) const QUERY: TextStyle = brand::geist(15., 400., 23.);
pub(crate) const TITLE: TextStyle = brand::geist(14., 410., 21.);
pub(crate) const KEY: TextStyle = font::META;
const META: TextStyle = brand::geist(12., 400., 18.);

pub(crate) fn field(th: &Theme, input: El, clear: Option<El>, hint: Option<&str>) -> El {
    let p = brand::palette(th);
    row()
        .w_full()
        .min_h(46.)
        .px(14.)
        .gap(12.)
        .center_y()
        .radius(brand::RADIUS_FIELD)
        .fill(p.well)
        .border(1., p.input)
        .child(rune::icon(&icon::SEARCH, icon::QUERY).color(p.muted_foreground))
        .child(input.grow(1.).shrink().min_w(0.))
        .children(clear)
        .children(hint.map(|keys| text::line(th, keys, KEY).color(p.muted_foreground)))
}

pub(crate) fn heading(th: &Theme, label: &str) -> El {
    row().w_full().px(10.).pt(12.).pb(6.).child(
        text::clipped(th, label, brand::geist(12., 540., 18.))
            .color(th.ink3)
            .shrink(),
    )
}

fn lines(th: &Theme, title: El, detail: &str) -> El {
    col()
        .w_full()
        .gap(3.)
        .px(11.)
        .py(10.)
        .radius(brand::RADIUS_CARD)
        .child(title.w_full().color(th.ink))
        .children((!detail.is_empty()).then(|| text::clipped(th, detail, META).color(th.ink3).w_full()))
}

pub(crate) fn summary(th: &Theme, title: &str, detail: &str) -> El {
    lines(th, text::clipped(th, title, TITLE), detail)
}

pub(crate) fn hit_row(s: &State, th: &Theme, hit: &SearchHit, current: bool) -> El {
    let (title, marks) = super::headline(hit);
    let style = if current {
        brand::geist(14., 540., 21.)
    } else {
        TITLE
    };
    let headline = text::clipped(th, title, style).spans(
        marks
            .into_iter()
            .map(|r| Span::new(r.start, r.end).weight(text::UI_STRONG.weight))
            .collect::<Vec<_>>(),
    );
    let detail = detail(s, hit);
    let item = lines(th, headline, &detail)
        .key(format!("hit-{}", hit.thread))
        .role("option")
        .label(format!("{title} {detail}"))
        .a11y_selected(current)
        .focusable(true)
        .hit();
    if current {
        item.fill(brand::palette(th).input)
    } else {
        motion::hover(item, th.hover)
    }
}

pub(super) fn detail(s: &State, hit: &SearchHit) -> String {
    let kind = match hit.field {
        SearchField::Title => return super::place(s, hit),
        SearchField::Branch => s.tr("Branch").to_owned(),
        SearchField::PullRequest => super::pull(hit).map_or_else(
            || s.tr("Pull request").to_owned(),
            |(number, _)| format!("{} #{number}", s.tr("Pull request")),
        ),
        SearchField::Message => s.tr("Message").to_owned(),
    };
    super::with_machine(s, hit, kind)
}
