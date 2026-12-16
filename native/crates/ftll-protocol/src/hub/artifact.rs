//! A swarm's artifacts (unit H5, `docs/COMMANDER.md` §3.3): documents agents publish for the
//! user to read and review, kept by the commander per project. Adopted from B3's Project Hub
//! artifacts.
//!
//! - **Versioned by slug.** Publishing a slug again makes its next version; every version stays
//!   readable. A body is a blob in the commander's store; a version names it by hash.
//! - **Kinds** ([`Kind`]): Markdown, HTML (shown as a preview image, opened in the browser from a
//!   signed, expiring link), JSON, an image, and references to code or a file in the publishing
//!   thread's checkout, opened in the files panel on that thread's machine.
//! - **Pinned, archived, restored, tagged.** Archiving hides an artifact from the list; restoring
//!   brings it back. Nothing is deleted.
//! - **Comments** ([`Comment`]) on the whole document or on a passage ([`Anchor`]), with replies
//!   and resolve. A passage's anchor is its quoted text: on a later version it holds while that
//!   text is still there ([`locate`]), and is marked outdated otherwise, never moved elsewhere.
//!   An agent's comment can ask the user ([`Comment::for_user`]): it waits in the Inbox until the
//!   user answers or resolves it.
//!
//! Agents reach artifacts through the `project_artifact` tool, publishing inline or by uploading a
//! file from their checkout (the satellite puts it on the commander as a blob and names it on the
//! call, [`crate::tool::Upload`]); clients through [`Command`], answered with a [`Reply`]. Wire
//! names are dotted under `artifact.`.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::hub::memory::Actor;
use crate::ids::{MachineId, ProjectId, ThreadId};
use crate::lane::BlobId;

/// The most bytes of a slug.
pub const MAX_SLUG: usize = 64;
/// The most characters of a title.
pub const MAX_TITLE: usize = 160;
/// Tags on one artifact, and the most bytes of one.
pub const MAX_TAGS: usize = 12;
pub const MAX_TAG: usize = 32;
/// The most bytes of a version's change note.
pub const MAX_NOTE: usize = 500;
/// The most bytes of content an agent publishes inline (it rides the tool call); more goes by
/// upload.
pub const MAX_INLINE: usize = 56 * 1024;
/// The most bytes of a text body (Markdown, JSON) by upload.
pub const MAX_TEXT: u64 = 2 * 1024 * 1024;
/// The most bytes of an HTML body: what the visuals' sanitizer takes.
pub const MAX_HTML: u64 = 60 * 1024;
/// The most bytes of an upload: an image.
pub const MAX_UPLOAD: u64 = 32 * 1024 * 1024;
/// Artifacts one project holds at most, archived ones included.
pub const MAX_ARTIFACTS: usize = 1_000;
/// Versions one artifact holds at most.
pub const MAX_VERSIONS: u64 = 500;
/// The most bytes of a comment, and of the passage it quotes.
pub const MAX_COMMENT: usize = 4 * 1024;
pub const MAX_QUOTE: usize = 1_000;
/// Comments, replies included, on one artifact at most.
pub const MAX_COMMENTS: usize = 2_000;
/// The most bytes of a reference's path.
pub const MAX_PATH: usize = 500;
/// Versions a history returns at most, newest first.
pub const HISTORY: usize = 200;
/// Lines a paged read returns when the agent doesn't say, and the most it may ask for.
pub const READ_LINES: u32 = 400;
pub const READ_MAX: u32 = 2_000;
/// How long a browser link to an HTML artifact works, in milliseconds.
pub const LINK_TTL: Millis = 10 * 60 * 1000;

// H1: the Artifact Studio's store
/// The most bytes of a store key, of one value as JSON, keys in one artifact's store, and bytes
/// of its values together.
pub const MAX_KV_KEY: usize = 128;
pub const MAX_KV_VALUE: usize = 16 * 1024;
pub const MAX_KV_KEYS: usize = 256;
pub const MAX_KV_BYTES: usize = 256 * 1024;

/// `key` as a store key, or why not: 1 to [`MAX_KV_KEY`] bytes, no control characters.
pub fn check_kv_key(key: &str) -> Result<(), String> {
    if key.is_empty() || key.len() > MAX_KV_KEY || key.chars().any(char::is_control) {
        return Err(format!(
            "a store key is 1 to {MAX_KV_KEY} bytes with no control characters"
        ));
    }
    Ok(())
}

/// One write to an artifact's store: `value` for `key`, or none to remove it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KvSet {
    pub key: String,
    #[serde(default)]
    pub value: Option<serde_json::Value>,
}

/// What an artifact is, which decides how it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Markdown,
    Html,
    Json,
    Image,
    /// A span of code in the publisher's checkout ([`Reference`]), with an optional snippet.
    CodeRef,
    /// A file in the publisher's checkout ([`Reference`]).
    FileRef,
}

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Markdown,
        Kind::Html,
        Kind::Json,
        Kind::Image,
        Kind::CodeRef,
        Kind::FileRef,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Markdown => "markdown",
            Kind::Html => "html",
            Kind::Json => "json",
            Kind::Image => "image",
            Kind::CodeRef => "code_ref",
            Kind::FileRef => "file_ref",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Kind::ALL.into_iter().find(|kind| kind.name() == text)
    }

    /// Whether its body is UTF-8 text a client reads with the artifact.
    pub fn is_text(self) -> bool {
        !matches!(self, Kind::Image)
    }

    /// The most bytes its body may be.
    pub fn max_size(self) -> u64 {
        match self {
            Kind::Image => MAX_UPLOAD,
            Kind::Html => MAX_HTML,
            Kind::Markdown | Kind::Json => MAX_TEXT,
            Kind::CodeRef | Kind::FileRef => MAX_INLINE as u64,
        }
    }
}

/// The media type of an image's bytes, by their signature: PNG, JPEG, GIF or WebP.
pub fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// `slug` as an artifact's slug, or why it isn't one: 1 to [`MAX_SLUG`] bytes of lowercase
/// letters, digits, `-`, `_` and `.`, starting with a letter or digit.
pub fn check_slug(slug: &str) -> Result<(), String> {
    let fine = !slug.is_empty()
        && slug.len() <= MAX_SLUG
        && slug.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'));
    if fine {
        Ok(())
    } else {
        Err(format!(
            "`{slug}` isn't a slug. Use 1 to {MAX_SLUG} lowercase letters, digits, `-`, `_` or `.`, \
             starting with a letter or digit, such as `login-plan`."
        ))
    }
}

/// `tags` trimmed, lowercased and without repeats, or why they can't be.
pub fn check_tags(tags: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let tag = tag.trim().to_lowercase();
        if tag.is_empty() || tag.len() > MAX_TAG || tag.chars().any(|c| c.is_control() || c == ',') {
            return Err(format!(
                "a tag is 1 to {MAX_TAG} bytes, with no commas: `{tag}` isn't"
            ));
        }
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    if out.len() > MAX_TAGS {
        return Err(format!("an artifact has at most {MAX_TAGS} tags"));
    }
    Ok(out)
}

/// What a `code_ref` or `file_ref` points at: a path in the checkout of the thread that published
/// it, on that thread's machine.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Reference {
    /// Relative to the checkout, `/`-separated.
    pub path: String,
    /// The first line of the span, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Its last line, when it is more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    /// The code itself, as the agent quoted it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub snippet: String,
    /// The thread whose checkout holds it, and its machine: set by the commander from the caller.
    pub thread: ThreadId,
    pub machine: MachineId,
}

/// `path` as a reference's path, or why not: relative, inside the checkout, not git's own.
pub fn check_ref_path(path: &str) -> Result<(), String> {
    let bad = path.is_empty()
        || path.len() > MAX_PATH
        || path.contains('\0')
        || path.contains('\\')
        || path.starts_with('/')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == ".." || part == "." || part == ".git");
    if bad {
        Err(format!(
            "`{path}` isn't a path in the checkout. Give it relative to the checkout, such as `src/main.rs`."
        ))
    } else {
        Ok(())
    }
}

/// An artifact as it is now: its newest version's look, and what the user did with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub slug: String,
    pub title: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    /// Its newest version.
    pub version: u64,
    pub size: u64,
    pub actor: Actor,
    /// The thread whose agent published the newest version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub created: Millis,
    pub updated: Millis,
    /// Comment threads not resolved.
    #[serde(default)]
    pub open_comments: u32,
}

/// One version of an artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub version: u64,
    pub title: String,
    pub kind: Kind,
    pub blob: BlobId,
    pub size: u64,
    pub mime: String,
    /// What changed, in the publisher's words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub actor: Actor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    pub at: Millis,
    /// For a `code_ref` or `file_ref`: what it points at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<Reference>,
}

/// Where a comment points.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Anchor {
    /// The whole document.
    Document,
    /// A passage, by its text as drawn: found again in later versions while it is still there.
    Text {
        quote: String,
        /// Which of the quote's places in the version it was written on, from 0, when it is
        /// there more than once.
        #[serde(default, skip_serializing_if = "is_zero")]
        occurrence: u32,
    },
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// One comment, or a reply to one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: u64,
    /// The comment it replies to; replies carry no anchor of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u64>,
    /// The version it was written on.
    pub version: u64,
    pub anchor: Anchor,
    pub text: String,
    pub actor: Actor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub at: Millis,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resolved: bool,
    /// An agent asks the user: it waits in the Inbox until answered or resolved.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_user: bool,
    /// Where its passage is in the version read, as a byte range of that version's text. `None`
    /// for the document, a reply, or a passage no longer there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<(u32, u32)>,
    /// Its passage isn't in the version read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outdated: bool,
}

/// A project's artifacts in brief, carried on its [`crate::hub::Hub`] so a client knows when to
/// read them again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Summary {
    /// Grows with every change: a version, a pin, an archive, a comment.
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub artifacts: u32,
    /// Comment threads not resolved.
    #[serde(default)]
    pub open_comments: u32,
    // H1: the Artifact Studio's store
    /// Grows with every write to any of its artifacts' stores, apart from `revision`.
    #[serde(default)]
    pub kv: u64,
}

// Passages

/// `text` as drawn, for finding a quote in it: for Markdown, without the markers that don't
/// draw (emphasis, code ticks, heading and quote marks, a link's target), and for every kind,
/// each run of whitespace as one space. Returns it with, for each of its bytes, the byte of
/// `text` it came from.
fn drawn(kind: Kind, text: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(text.len());
    let mut from = Vec::with_capacity(text.len());
    let markdown = kind == Kind::Markdown;
    let bytes = text.as_bytes();
    let mut line_start = true;
    let mut i = 0;
    while i < text.len() {
        let c = text[i..].chars().next().unwrap_or(' ');
        let len = c.len_utf8();
        if markdown {
            // A line's block markers: `#`s, `>`s and a list's `-`, `*`, `+` before a space.
            if line_start {
                let rest = &text[i..];
                let marker = rest
                    .bytes()
                    .take_while(|b| matches!(b, b'#' | b'>' | b' ' | b'\t'))
                    .count();
                let list = rest[marker..]
                    .strip_prefix(['-', '*', '+'])
                    .filter(|after| after.starts_with(' '))
                    .map_or(0, |_| 2);
                if marker + list > 0 {
                    i += marker + list;
                    line_start = false;
                    continue;
                }
            }
            match c {
                '*' | '_' | '`' | '~' => {
                    i += 1;
                    continue;
                }
                // A link's target: `](...)` draws nothing after the `]`.
                ']' if bytes.get(i + 1) == Some(&b'(') => {
                    let close = text[i..].find(')').map_or(text.len(), |n| i + n + 1);
                    i = close;
                    continue;
                }
                '[' | ']' => {
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }
        if c.is_whitespace() {
            if c == '\n' {
                line_start = true;
            }
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
                from.push(i);
            }
        } else {
            line_start = false;
            out.push(c);
            from.extend(std::iter::repeat_n(i, len));
        }
        i += len;
    }
    (out, from)
}

/// The quote as it is compared: each run of whitespace one space, trimmed.
fn squeeze(quote: &str) -> String {
    quote.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every place `quote` is in `text` (a version's body of `kind`), as byte ranges of `text`, in
/// order. Case and Markdown's markers don't matter; the words do.
pub fn places(kind: Kind, text: &str, quote: &str) -> Vec<Range<usize>> {
    let quote = squeeze(quote);
    if quote.is_empty() {
        return Vec::new();
    }
    let (drawn, from) = drawn(kind, text);
    let hay = drawn.to_lowercase();
    let needle = quote.to_lowercase();
    // Lowercasing may change byte lengths; fall back to an exact search when it did.
    let (hay, needle) = if hay.len() == drawn.len() && needle.len() == quote.len() {
        (hay, needle)
    } else {
        (drawn, quote)
    };
    hay.match_indices(&needle)
        .filter_map(|(at, _)| {
            let start = *from.get(at)?;
            let last = *from.get(at + needle.len() - 1)?;
            let last_len = text[last..].chars().next().map_or(1, char::len_utf8);
            Some(start..last + last_len)
        })
        .collect()
}

/// Where `quote`'s `occurrence`th place is in `text`, or `None` when the quote isn't there: the
/// passage is outdated. A quote there fewer times than `occurrence` takes its last place: the
/// passage is still in the document.
pub fn locate(kind: Kind, text: &str, quote: &str, occurrence: u32) -> Option<Range<usize>> {
    let mut places = places(kind, text, quote);
    let n = (occurrence as usize).min(places.len().checked_sub(1)?);
    Some(places.swap_remove(n))
}

/// Which of `quote`'s places in `text` is the first to start at or after byte `at`, from 0 (the
/// last when none does): how a client that knows roughly where a selection is names it.
pub fn occurrence_at(kind: Kind, text: &str, quote: &str, at: usize) -> u32 {
    let places = places(kind, text, quote);
    let n = places
        .iter()
        .position(|range| range.start >= at)
        .unwrap_or(places.len().saturating_sub(1));
    n as u32
}

/// Only an admin client can make or revoke a read-only link. A mutation names the
/// generation it saw, so a delayed request cannot re-open a revoked link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Share {
    Check,
    Create {
        generation: String,
    },
    /// Include the comments written on this revision, through the last one
    /// the person reviewed. Newer comments never become part of the link.
    CreateWithComments {
        generation: String,
        through: u64,
    },
    Revoke {
        generation: String,
    },
}

/// Artifact commands a client sends its commander. Each changes something only as the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Every artifact not archived, or with `archived` the archived ones. Replies
    /// [`Reply::Listing`].
    #[serde(rename = "artifact.list")]
    List {
        project: ProjectId,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        archived: bool,
    },
    /// An artifact at its newest version, or at `version`, with its comments anchored there.
    /// Replies [`Reply::Artifact`].
    #[serde(rename = "artifact.read")]
    Read {
        project: ProjectId,
        slug: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<u64>,
    },
    /// Its versions, newest first. Replies [`Reply::History`].
    #[serde(rename = "artifact.history")]
    History { project: ProjectId, slug: String },
    /// Pin or unpin it. Replies [`Reply::Changed`].
    #[serde(rename = "artifact.pin")]
    Pin {
        project: ProjectId,
        slug: String,
        pinned: bool,
    },
    /// Archive it, or restore it with `archived: false`. Replies [`Reply::Changed`].
    #[serde(rename = "artifact.archive")]
    Archive {
        project: ProjectId,
        slug: String,
        archived: bool,
    },
    /// Set its tags. Replies [`Reply::Changed`].
    #[serde(rename = "artifact.tag")]
    Tag {
        project: ProjectId,
        slug: String,
        tags: Vec<String>,
    },
    /// Comment on `version` at `anchor`, or reply to comment `parent`. Replies
    /// [`Reply::Commented`].
    #[serde(rename = "artifact.comment")]
    Comment {
        project: ProjectId,
        slug: String,
        version: u64,
        anchor: Anchor,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<u64>,
    },
    /// Resolve comment `comment`, or reopen it with `resolved: false`. Replies
    /// [`Reply::Changed`].
    #[serde(rename = "artifact.resolve")]
    Resolve {
        project: ProjectId,
        slug: String,
        comment: u64,
        resolved: bool,
    },
    /// An HTML version as a PNG `width` points wide in the dark or light theme, rendered as
    /// visuals are. Replies [`crate::visual::Reply::Rendered`].
    #[serde(rename = "artifact.preview")]
    Preview {
        project: ProjectId,
        slug: String,
        version: u64,
        dark: bool,
        width: u32,
    },
    // Share one immutable version (N3)
    #[serde(rename = "artifact.share")]
    Share {
        project: ProjectId,
        slug: String,
        version: u64,
        share: Share,
    },
    /// A signed link to an HTML version as a page, for the system browser: read-only, working
    /// for [`LINK_TTL`], refused (403) after. Replies [`crate::visual::Reply::Link`].
    #[serde(rename = "artifact.open")]
    Open {
        project: ProjectId,
        slug: String,
        version: u64,
        dark: bool,
    },
    // H1: the Artifact Studio's store
    /// An artifact's key-value store, which its interactive HTML reads and writes through the
    /// studio's bridge: read it, or with `set` write one key first. Replies [`Reply::Kv`].
    #[serde(rename = "artifact.kv")]
    Kv {
        project: ProjectId,
        slug: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        set: Option<KvSet>,
    },
}

impl Command {
    pub fn project(&self) -> &ProjectId {
        match self {
            Command::List { project, .. }
            | Command::Read { project, .. }
            | Command::History { project, .. }
            | Command::Pin { project, .. }
            | Command::Archive { project, .. }
            | Command::Tag { project, .. }
            | Command::Comment { project, .. }
            | Command::Resolve { project, .. }
            | Command::Preview { project, .. }
            | Command::Share { project, .. }
            | Command::Open { project, .. }
            | Command::Kv { project, .. } => project,
        }
    }

    pub fn changes(&self) -> bool {
        matches!(
            self,
            Command::Pin { .. }
                | Command::Archive { .. }
                | Command::Tag { .. }
                | Command::Comment { .. }
                | Command::Resolve { .. }
                | Command::Share { .. }
                | Command::Kv { set: Some(_), .. }
        )
    }
}

#[expect(
    clippy::large_enum_variant,
    reason = "one reply at a time, never held in bulk: boxing would only cost a hop"
)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "artifact.share")]
    Share {
        generation: String,
        link: Option<String>,
        expires: Option<crate::Millis>,
        /// How many comments were included in the immutable page.
        #[serde(default)]
        comments: u32,
    },
    #[serde(rename = "artifact.listing")]
    Listing {
        project: ProjectId,
        summary: Summary,
        artifacts: Vec<Artifact>,
    },
    #[serde(rename = "artifact.artifact")]
    Artifact {
        project: ProjectId,
        artifact: Artifact,
        /// The version read.
        version: Version,
        /// Its body, for a text kind.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// Every comment, anchored to the version read, oldest first.
        comments: Vec<Comment>,
        /// The Board tasks that link it (S5).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tasks: Vec<crate::hub::board::TaskRef>,
    },
    #[serde(rename = "artifact.history")]
    History {
        project: ProjectId,
        slug: String,
        versions: Vec<Version>,
    },
    #[serde(rename = "artifact.changed")]
    Changed { project: ProjectId, slug: String },
    #[serde(rename = "artifact.commented")]
    Commented {
        project: ProjectId,
        slug: String,
        comment: u64,
    },
    // H1: the Artifact Studio's store
    /// An artifact's whole store after the read or write, at its own `revision` (it grows with
    /// each write to this artifact's store).
    #[serde(rename = "artifact.kv")]
    Kv {
        project: ProjectId,
        slug: String,
        revision: u64,
        entries: std::collections::BTreeMap<String, serde_json::Value>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passage_is_found_as_drawn_and_lost_when_its_words_go() {
        let v1 = "# Plan\n\nWe ship the **login page** first, then [the API](https://x.dev).\n";
        let range = locate(Kind::Markdown, v1, "ship the login page", 0).unwrap();
        assert_eq!(&v1[range], "ship the **login page");
        let range = locate(Kind::Markdown, v1, "then the API", 0).unwrap();
        assert_eq!(&v1[range], "then [the API");
        // Moved, rewrapped and re-marked: still there.
        let v2 = "# Plan\n\nIntro.\n\n- We *ship the login\n  page* first.\n";
        assert!(locate(Kind::Markdown, v2, "ship the login page", 0).is_some());
        // Its words gone: outdated.
        let v3 = "# Plan\n\nWe ship the signup page first.\n";
        assert_eq!(locate(Kind::Markdown, v3, "ship the login page", 0), None);
        // The second of two places, and a later version with only one.
        let twice = "a cat, a dog, a cat";
        assert_eq!(locate(Kind::Json, twice, "a cat", 1), Some(14..19));
        assert_eq!(occurrence_at(Kind::Json, twice, "a cat", 10), 1);
        assert_eq!(locate(Kind::Json, "only a cat", "a cat", 1), Some(5..10));
        assert_eq!(locate(Kind::Json, "x", "  ", 0), None);
        // Non-ASCII text keeps its byte ranges whole.
        let accents = "Café **déjà** vu";
        let range = locate(Kind::Markdown, accents, "déjà vu", 0).unwrap();
        assert_eq!(&accents[range], "déjà** vu");
    }

    #[test]
    fn slugs_tags_paths_and_images_are_checked() {
        assert!(check_slug("login-plan.v2").is_ok());
        for bad in ["", "-x", "Plan", "a b", "a/b", &"x".repeat(MAX_SLUG + 1)] {
            assert!(check_slug(bad).is_err(), "{bad}");
        }
        assert_eq!(
            check_tags(&[" UI ".into(), "ui".into(), "spec".into()]).unwrap(),
            ["ui", "spec"]
        );
        assert!(check_tags(&["a,b".into()]).is_err());
        assert!(check_ref_path("src/main.rs").is_ok());
        for bad in ["/etc/passwd", "../x", "a/../b", ".git/config", "a//b", ""] {
            assert!(check_ref_path(bad).is_err(), "{bad}");
        }
        assert_eq!(image_mime(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(image_mime(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(image_mime(b"<svg>"), None);
        let wire = serde_json::to_value(crate::Command::Artifact(Command::Read {
            project: "p".into(),
            slug: "plan".into(),
            version: Some(2),
        }))
        .unwrap();
        assert_eq!(wire["command"], "artifact.read");
        let anchor = serde_json::to_value(Anchor::Text {
            quote: "x".into(),
            occurrence: 0,
        })
        .unwrap();
        assert_eq!(anchor, serde_json::json!({ "on": "text", "quote": "x" }));
    }
}
