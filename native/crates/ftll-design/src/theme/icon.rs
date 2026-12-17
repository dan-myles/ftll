//! FTLL's icon set: thin-stroke line icons on a 24-unit grid, drawn at [`SIZE`] or [`SMALL`]
//! points in their element's colour. Rasterised once per size and colour into Rune's glyph atlas,
//! so an icon costs one textured quad a frame and nothing to rebuild.
//!
//! The paths are Lucide's (<https://lucide.dev>), ISC licence, copied unchanged:
//!
//! > ISC License. Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2022 as part
//! > of Feather (MIT). All other copyright (c) for Lucide are held by Lucide Contributors 2022.
//! > Permission to use, copy, modify, and/or distribute this software for any purpose with or
//! > without fee is hereby granted, provided that the above copyright notice and this permission
//! > notice appear in all copies.
//!
//! An icon names an action or a kind of thing (a folder, a branch, a terminal). It never carries
//! state: status is a pixel mark (`parts::mark`), so the two registers stay apart.

pub mod rail;

use rune::{Color, El, Icon};

/// The check above the empty Issues page.
pub const EMPTY: f32 = 34.;
/// The branch above an empty pull request or GitHub issue list.
pub const EMPTY_BRANCH: f32 = 36.;
/// A destination in the rail.
pub const RAIL: f32 = 20.0;
/// An icon on a row or a button: 16 pt.
pub const SIZE: f32 = 16.0;
/// An icon inside a line of meta text: 14 pt.
pub const SMALL: f32 = 14.0;
/// A key's glyph (return, shift) inside a key cap or a button's key hint: the hint's text size.
pub const KEY: f32 = 13.0;
/// Search fields and command rows share a 17 pt icon column.
pub const QUERY: f32 = 17.0;
/// Every size an icon may be drawn at. Pixel marks (`size::MARK`) are the other icon role.
pub const SIZES: [f32; 7] = [SIZE, SMALL, KEY, QUERY, RAIL, EMPTY, EMPTY_BRANCH];
/// The stroke, in grid units (24 to the icon): 1.75, which is 1.17 pt at 16 pt and 1.02 pt at
/// 14 pt. Lucide's own 2 read a little heavy beside Geist at 13 pt.
pub const STROKE: &str = "1.75";
/// The grid every icon is drawn on.
pub const GRID: f32 = 24.0;

macro_rules! lucide {
    ($name:ident, $slug:literal, $body:literal) => {
        pub static $name: Icon = Icon {
            name: concat!("ftll-", $slug),
            view: GRID,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>"
            ),
        };
    };
}

lucide!(
    SQUARE_PEN,
    "square-pen",
    r#"<path d="M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/><path d="M18.375 2.625a1 1 0 0 1 3 3l-9.013 9.014a2 2 0 0 1-.853.505l-2.873.84a.5.5 0 0 1-.62-.62l.84-2.873a2 2 0 0 1 .506-.852z"/>"#
);
lucide!(
    SEARCH,
    "search",
    r#"<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>"#
);
lucide!(
    FOLDER,
    "folder",
    r#"<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>"#
);
lucide!(
    GIT_BRANCH,
    "git-branch",
    r#"<line x1="6" x2="6" y1="3" y2="15"/><circle cx="18" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M18 9a9 9 0 0 1-9 9"/>"#
);
lucide!(
    GIT_PULL_REQUEST,
    "git-pull-request",
    r#"<circle cx="18" cy="18" r="3"/><circle cx="6" cy="6" r="3"/><path d="M13 6h3a2 2 0 0 1 2 2v7"/><line x1="6" x2="6" y1="9" y2="21"/>"#
);
lucide!(CHEVRON_RIGHT, "chevron-right", r#"<path d="m9 18 6-6-6-6"/>"#);
lucide!(CHEVRON_DOWN, "chevron-down", r#"<path d="m6 9 6 6 6-6"/>"#);
lucide!(PLUS, "plus", r#"<path d="M5 12h14"/><path d="M12 5v14"/>"#);
lucide!(
    COPY,
    "copy",
    r#"<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>"#
);
lucide!(
    GIT_FORK,
    "git-fork",
    r#"<circle cx="12" cy="18" r="3"/><circle cx="6" cy="6" r="3"/><circle cx="18" cy="6" r="3"/><path d="M18 9v2c0 .6-.4 1-1 1H7c-.6 0-1-.4-1-1V9"/><path d="M12 12v3"/>"#
);
lucide!(
    PIN,
    "pin",
    r#"<path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/>"#
);
lucide!(
    ARCHIVE,
    "archive",
    r#"<rect width="20" height="5" x="2" y="3" rx="1"/><path d="M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8"/><path d="M10 12h4"/>"#
);
lucide!(
    SETTINGS,
    "settings",
    r#"<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>"#
);
lucide!(
    KEYBOARD,
    "keyboard",
    r#"<path d="M10 8h.01"/><path d="M12 12h.01"/><path d="M14 8h.01"/><path d="M16 12h.01"/><path d="M18 8h.01"/><path d="M6 8h.01"/><path d="M7 16h10"/><path d="M8 12h.01"/><rect width="20" height="16" x="2" y="4" rx="2"/>"#
);
lucide!(
    COMMAND,
    "command",
    r#"<path d="M15 6v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3V6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3"/>"#
);
lucide!(
    TERMINAL,
    "terminal",
    r#"<polyline points="4 17 10 11 4 5"/><line x1="12" x2="20" y1="19" y2="19"/>"#
);
lucide!(
    FILES,
    "files",
    r#"<path d="M20 7h-3a2 2 0 0 1-2-2V2"/><path d="M9 18a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h7l4 4v10a2 2 0 0 1-2 2Z"/><path d="M3 7.6v12.8A1.6 1.6 0 0 0 4.6 22h9.8"/>"#
);
lucide!(
    FILE_DIFF,
    "file-diff",
    r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M9 10h6"/><path d="M12 13V7"/><path d="M9 17h6"/>"#
);
lucide!(
    UNDO_2,
    "undo-2",
    r#"<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5a5.5 5.5 0 0 1-5.5 5.5H11"/>"#
);
lucide!(
    ARROW_UP,
    "arrow-up",
    r#"<path d="m5 12 7-7 7 7"/><path d="M12 19V5"/>"#
);
// The composer's disc while a run goes and Return queues: add it after.
lucide!(
    LIST_PLUS,
    "list-plus",
    r#"<path d="M11 12H3"/><path d="M16 6H3"/><path d="M16 18H3"/><path d="M18 9v6"/><path d="M21 12h-6"/>"#
);
lucide!(
    SQUARE,
    "square",
    r#"<rect width="18" height="18" x="3" y="3" rx="2"/>"#
);
lucide!(X, "x", r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#);
// N2: read aloud and dictation.
lucide!(
    VOLUME_2,
    "volume-2",
    r#"<path d="M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z"/><path d="M16 9a5 5 0 0 1 0 6"/><path d="M19.364 18.364a9 9 0 0 0 0-12.728"/>"#
);
lucide!(
    MIC,
    "mic",
    r#"<path d="M12 19v3"/><path d="M19 10v2a7 7 0 0 1-14 0v-2"/><rect x="9" y="2" width="6" height="13" rx="3"/>"#
);
lucide!(
    ELLIPSIS,
    "ellipsis",
    r#"<circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/><circle cx="5" cy="12" r="1"/>"#
);
lucide!(
    STAR,
    "star",
    r#"<path d="M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.123 2.123 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.123 2.123 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.122 2.122 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.122 2.122 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.122 2.122 0 0 0 1.597-1.16z"/>"#
);
lucide!(
    GAUGE,
    "gauge",
    r#"<path d="m12 14 4-4"/><path d="M3.34 19a10 10 0 1 1 17.32 0"/>"#
);
lucide!(
    CLOCK,
    "clock",
    r#"<circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/>"#
);
lucide!(
    CORNER_DOWN_RIGHT,
    "corner-down-right",
    r#"<polyline points="15 10 20 15 15 20"/><path d="M4 4v7a4 4 0 0 0 4 4h12"/>"#
);
lucide!(
    LIST_FILTER,
    "list-filter",
    r#"<path d="M3 6h18"/><path d="M7 12h10"/><path d="M10 18h4"/>"#
);
lucide!(
    PANEL_RIGHT,
    "panel-right",
    r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M15 3v18"/>"#
);
lucide!(
    PANEL_LEFT,
    "panel-left",
    r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M9 3v18"/>"#
);
lucide!(
    INBOX,
    "inbox",
    r#"<polyline points="22 12 16 12 14 15 10 15 8 12 2 12"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/>"#
);
// Roles (O2): Settings › This Mac.
lucide!(
    LAPTOP,
    "laptop",
    r#"<path d="M18 5a2 2 0 0 1 2 2v8.526a2 2 0 0 0 .212.897l1.068 2.127a1 1 0 0 1-.9 1.45H3.62a1 1 0 0 1-.9-1.45l1.068-2.127A2 2 0 0 0 4 15.526V7a2 2 0 0 1 2-2z"/><path d="M20.054 15.987H3.946"/>"#
);
lucide!(
    SERVER,
    "server",
    r#"<rect width="20" height="8" x="2" y="2" rx="2" ry="2"/><rect width="20" height="8" x="2" y="14" rx="2" ry="2"/><line x1="6" x2="6.01" y1="6" y2="6"/><line x1="6" x2="6.01" y1="18" y2="18"/>"#
);
lucide!(
    BOT,
    "bot",
    r#"<path d="M12 8V4H8"/><rect width="16" height="12" x="4" y="8" rx="2"/><path d="M2 14h2"/><path d="M20 14h2"/><path d="M15 13v2"/><path d="M9 13v2"/>"#
);
lucide!(
    INFO,
    "info",
    r#"<circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/>"#
);
lucide!(CHECK, "check", r#"<path d="M20 6 9 17l-5-5"/>"#);
lucide!(
    TRASH_2,
    "trash-2",
    r#"<path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/><line x1="10" x2="10" y1="11" y2="17"/><line x1="14" x2="14" y1="11" y2="17"/>"#
);
lucide!(
    LIST_TREE,
    "list-tree",
    r#"<path d="M21 12h-8"/><path d="M21 6H8"/><path d="M21 18h-8"/><path d="M3 6v4c0 1.1.9 2 2 2h3"/><path d="M3 10v6c0 1.1.9 2 2 2h3"/>"#
);
lucide!(
    FILE_TEXT,
    "file-text",
    r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M10 9H8"/><path d="M16 13H8"/><path d="M16 17H8"/>"#
);
lucide!(
    GLOBE,
    "globe",
    r#"<circle cx="12" cy="12" r="10"/><path d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20"/><path d="M2 12h20"/>"#
);
lucide!(
    WRENCH,
    "wrench",
    r#"<path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z"/>"#
);
lucide!(
    FILE_SEARCH,
    "file-search",
    r#"<path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M4.268 21a2 2 0 0 0 1.727 1H18a2 2 0 0 0 2-2V7l-5-5H6a2 2 0 0 0-2 2v3"/><path d="m9 18-1.5-1.5"/><circle cx="5" cy="14" r="3"/>"#
);
lucide!(CHEVRON_LEFT, "chevron-left", r#"<path d="m15 18-6-6 6-6"/>"#);

lucide!(
    MESSAGES_SQUARE,
    "messages-square",
    r#"<path d="M14 9a2 2 0 0 1-2 2H6l-4 4V4a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2z"/><path d="M18 9h2a2 2 0 0 1 2 2v11l-4-4h-6a2 2 0 0 1-2-2v-1"/>"#
);

/// Stop: a filled square, so it never reads as an empty checkbox. Not Lucide's; drawn on the same
/// grid.
pub static STOP: Icon = Icon {
    name: "ftll-stop",
    view: GRID,
    body: r#"<rect width="10" height="10" x="7" y="7" rx="2" fill="currentColor"/>"#,
};
lucide!(
    PENCIL,
    "pencil",
    r#"<path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/>"#
);

// terminal: splitting a pane beside, and below.
lucide!(
    COLUMNS_2,
    "columns-2",
    r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M12 3v18"/>"#
);
lucide!(
    ROWS_2,
    "rows-2",
    r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M3 12h18"/>"#
);

lucide!(
    MAXIMIZE,
    "maximize",
    r#"<path d="M8 3H5a2 2 0 0 0-2 2v3"/><path d="M21 8V5a2 2 0 0 0-2-2h-3"/><path d="M3 16v3a2 2 0 0 0 2 2h3"/><path d="M16 21h3a2 2 0 0 0 2-2v-3"/>"#
);

// Agents' visuals (V1): a visual card's actions.
lucide!(
    MAXIMIZE_2,
    "maximize-2",
    r#"<path d="M15 3h6v6"/><path d="m21 3-7 7"/><path d="m3 21 7-7"/><path d="M9 21H3v-6"/>"#
);
lucide!(
    DOWNLOAD,
    "download",
    r#"<path d="M12 15V3"/><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><path d="m7 10 5 5 5-5"/>"#
);
lucide!(
    LINK,
    "link",
    r#"<path d="M10 14L14 10M8 10L5 13A4 4 0 0 0 11 19L14 16M10 8L13 5A4 4 0 1 1 19 11L16 14"/>"#
);
lucide!(
    EXTERNAL_LINK,
    "external-link",
    r#"<path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>"#
);

// Build hosts and device mirrors (F1): a leased device.
lucide!(
    SMARTPHONE,
    "smartphone",
    r#"<rect width="14" height="20" x="5" y="2" rx="2" ry="2"/><path d="M12 18h.01"/>"#
);

// Baku (B1): a thread's 3D scene.
lucide!(
    BOX,
    "box",
    r#"<path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/>"#
);

// Issues agents file (I1): the Issues screen's rail entry.
lucide!(
    FLAG,
    "flag",
    r#"<path d="M4 15s1-1 4-1 5 2 8 2 4-1 4-1V3s-1 1-4 1-5-2-8-2-4 1-4 1z"/><path d="M4 22v-7"/>"#
);

// Swarms on the rail (B1): one orchestrator fanning work out.
lucide!(
    NETWORK,
    "network",
    r#"<rect x="16" y="16" width="6" height="6" rx="1"/><rect x="2" y="16" width="6" height="6" rx="1"/><rect x="9" y="2" width="6" height="6" rx="1"/><path d="M5 16v-3a1 1 0 0 1 1-1h12a1 1 0 0 1 1 1v3"/><path d="M12 12V8"/>"#
);

lucide!(
    SHIELD,
    "shield",
    r#"<path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/>"#
);

lucide!(
    LOCK,
    "lock",
    r#"<rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>"#
);

/// Every general-purpose icon, for the audit and the gallery.
pub fn all() -> [&'static Icon; 62] {
    [
        // Swarms on the rail (B1)
        &NETWORK,
        // Issues agents file (I1)
        &FLAG,
        // Baku (B1)
        &BOX,
        &MAXIMIZE,
        // Build hosts and device mirrors (F1)
        &SMARTPHONE,
        // Agents' visuals (V1)
        &MAXIMIZE_2,
        &DOWNLOAD,
        &LINK,
        &EXTERNAL_LINK,
        &SQUARE_PEN,
        &SEARCH,
        &FOLDER,
        &GIT_BRANCH,
        &GIT_PULL_REQUEST,
        &CHEVRON_RIGHT,
        &CHEVRON_DOWN,
        &PLUS,
        &COPY,
        &GIT_FORK,
        &PIN,
        &ARCHIVE,
        &SETTINGS,
        &KEYBOARD,
        &COMMAND,
        &SHIELD,
        &LOCK,
        &TERMINAL,
        &FILES,
        &FILE_DIFF,
        &UNDO_2,
        &ARROW_UP,
        &LIST_PLUS,
        &SQUARE,
        &X,
        &ELLIPSIS,
        &STAR,
        &GAUGE,
        &CLOCK,
        &CORNER_DOWN_RIGHT,
        &LIST_FILTER,
        &PANEL_RIGHT,
        &PANEL_LEFT,
        &INBOX,
        &SERVER,
        &LAPTOP,
        &BOT,
        &CHECK,
        &INFO,
        &TRASH_2,
        &PENCIL,
        &LIST_TREE,
        &FILE_TEXT,
        &GLOBE,
        &WRENCH,
        &FILE_SEARCH,
        &STOP,
        &CHEVRON_LEFT,
        &MESSAGES_SQUARE,
        &COLUMNS_2,
        &ROWS_2,
        &VOLUME_2,
        &MIC,
    ]
}

/// A note in a list of checks, on the same grid as its pass and fail marks.
pub fn info(c: Color) -> El {
    rune::icon(&INFO, super::size::MARK)
        .color(c)
        .role("icon")
        .label("Information")
}

/// `i` at [`SIZE`] in `c`.
pub fn icon(i: &'static Icon, c: Color) -> El {
    rune::icon(i, SIZE).color(c)
}

/// `i` at [`SMALL`] in `c`, inside a line of meta.
pub fn small(i: &'static Icon, c: Color) -> El {
    rune::icon(i, SMALL).color(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One set: every icon on the 24 grid, drawn with the set's stroke (Stop is the one filled
    /// shape), and no name twice.
    #[test]
    fn every_icon_is_on_the_grid_with_the_sets_stroke() {
        let mut names = std::collections::HashSet::new();
        for i in all() {
            assert_eq!(i.view, GRID, "{} is on the 24 grid", i.name);
            assert!(i.name.starts_with("ftll-"), "{}", i.name);
            assert!(names.insert(i.name), "{} twice", i.name);
            if i.name != "ftll-stop" {
                assert!(
                    i.body.contains(&format!(r#"stroke-width="{STROKE}""#)),
                    "{} uses the set's stroke",
                    i.name
                );
            }
        }
        assert!(SIZES.contains(&SIZE) && SIZES.contains(&SMALL));
    }
}
