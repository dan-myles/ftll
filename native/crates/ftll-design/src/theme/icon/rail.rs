//! Paper's Rail component uses a 20 pt grid and square stroke ends.
use rune::Icon;

macro_rules! glyph {
    ($name:ident, $body:literal) => {
        pub static $name: Icon = Icon {
            name: concat!("ftll-rail-", stringify!($name)),
            view: super::RAIL,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="square" stroke-linejoin="miter">"#,
                $body,
                "</g>"
            ),
        };
    };
}

glyph!(
    INBOX,
    r#"<path d="M3 11 5.5 4H14.5L17 11V16H3ZM3 11H7L8 13H12L13 11H17"/>"#
);
glyph!(
    THREADS,
    r#"<path d="M3 4H13V11H7L4 13.5V11H3ZM15.5 7.5H17V14H16V16.5L13 14H9"/>"#
);
glyph!(
    SWARMS,
    r#"<path d="M8 3H12V7H8ZM3 13H7V17H3ZM13 13H17V17H13ZM10 7V10M5 13V10H15V13"/>"#
);
glyph!(
    ISSUES,
    r#"<circle cx="10" cy="10" r="6.5"/><rect x="9" y="9" width="2" height="2" fill="currentColor" stroke="none"/>"#
);
glyph!(
    MACHINES,
    r#"<path d="M3 4H17V9H3ZM3 11H17V16H3Z"/><path fill="currentColor" stroke="none" d="M5.5 6H7V7.5H5.5ZM5.5 13H7V14.5H5.5Z"/>"#
);
glyph!(
    SEARCH,
    r#"<circle cx="8.5" cy="8.5" r="5"/><path d="M12.5 12.5 16.5 16.5"/>"#
);
glyph!(
    SETTINGS,
    r#"<path d="M3 6H6M10 6H17M3 14H11M15 14H17M6 4H10V8H6ZM11 12H15V16H11Z"/>"#
);

pub static CODE: Icon = Icon {
    name: "ftll-rail-code",
    view: super::GRID,
    body: r#"<path d="M7 6L1.5 12L7 18M17 6L22.5 12L17 18M14.5 3L9.5 21" fill="none" stroke="currentColor" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

glyph!(
    ADD_FOLDER,
    r#"<path d="M2 15V4H8L10 6H18V10M2 15H10M15 12V18M12 15H18"/>"#
);

glyph!(
    ACCOUNT,
    r#"<circle cx="10" cy="6" r="3"/><path d="M4 18v-1a6 5 0 0 1 12 0v1"/>"#
);

glyph!(REFRESH, r#"<path d="M16.5 8A7 7 0 1 0 16 14M16.5 3V8H11.5"/>"#);
glyph!(UP, r#"<path d="m5 12 5-5 5 5"/>"#);
