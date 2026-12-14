//! `project_artifact` (the model sees `ftll_project_artifact`): the swarm's versioned artifacts,
//! for the threads of a project whose swarm is on. Unit H5; see `ftll_protocol::hub::artifact`.
//!
//! `publish` takes the body inline (`content`) or as a file in the caller's checkout (`path`): the
//! satellite reads that file, uploads it to the commander and names it on the call
//! (`ftll_protocol::tool::Upload`), so the commander never sees a path from the model as a file.

use ftll_protocol::hub::artifact::{Anchor, MAX_INLINE, MAX_UPLOAD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::registry::ToolSpec;

pub const NAME: &str = "project_artifact";

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Your project's artifacts: documents you publish for the user to read and review in the \
swarm's Artifacts tab. Each has a `slug`; publishing a slug again makes its next version, and every version \
stays readable. Kinds: markdown, html (at most 60 KB; shown live in the app's studio, as a static preview elsewhere), \
json, image, code_ref (a span of code in your checkout: `ref_path`, `line`, `end_line`, and the code as \
`content`), file_ref (a file in your checkout: `ref_path`). Actions: `list`; `read` (paged by line, with \
its comments); `history`; `publish` (`slug`, `title`, `kind`, and `content` inline or `path`, a file in your \
checkout, for anything large or binary; `note` says what changed); `pin`, `unpin`, `archive`, `restore`, \
`tag`; `comment` (on a passage with `quote`, or the whole document; `reply_to` answers a comment; \
`for_user: true` asks the user, who sees it in their Inbox); `resolve` (`comment`, `resolved`). An html \
artifact may be interactive: the user's app runs it live in a sandbox (scripts, no network) with `window.ftll` \
for live data it declares in `<meta name=\"ftll-data\" content=\"store swarm threads\">`. `store_read` and \
`store_write` (`key`, `value`; null removes it) reach that artifact's key-value store, which the page sees \
change live.",
    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "enum": ["list", "read", "history", "publish", "pin", "unpin", "archive", "restore", "tag",
                         "comment", "resolve", "store_read", "store_write"],
                "description": "What to do."
            },
            "slug": {
                "type": "string",
                "description": "Every action but list: the artifact, such as `login-plan` (lowercase letters, digits, `-`, `_`, `.`)."
            },
            "title": { "type": "string", "description": "publish: its title (the slug's first version needs one)." },
            "kind": {
                "type": "string",
                "enum": ["markdown", "html", "json", "image", "code_ref", "file_ref"],
                "description": "publish: what it is (the slug's first version needs one; markdown by default after)."
            },
            "content": {
                "type": "string",
                "maxLength": MAX_INLINE,
                "description": "publish: the body inline. For code_ref, the code it points at."
            },
            "path": {
                "type": "string",
                "description": format!("publish: a file in your checkout to upload as the body instead of `content` (up to {} MB): an image, or a long document.", MAX_UPLOAD / (1024 * 1024))
            },
            "ref_path": { "type": "string", "description": "publish code_ref, file_ref: the file it points at, relative to your checkout." },
            "line": { "type": "integer", "minimum": 1, "description": "publish code_ref: the first line. read: the first line to return (from 1)." },
            "end_line": { "type": "integer", "minimum": 1, "description": "publish code_ref: the last line." },
            "note": { "type": "string", "description": "publish: what changed in this version." },
            "tags": { "type": "array", "items": { "type": "string" }, "description": "publish, tag: its tags (tag replaces them)." },
            "version": { "type": "integer", "minimum": 1, "description": "read: a version other than the newest. comment: the version you read (the newest by default)." },
            "limit": { "type": "integer", "minimum": 1, "maximum": 2000, "description": "read: how many lines (400 by default)." },
            "archived": { "type": "boolean", "description": "list: the archived artifacts instead." },
            "text": { "type": "string", "description": "comment: what you say." },
            "quote": { "type": "string", "description": "comment: the passage it is about, as the text reads (without it, the whole document)." },
            "occurrence": { "type": "integer", "minimum": 0, "description": "comment: which place of `quote`, from 0, when it is there more than once." },
            "reply_to": { "type": "integer", "minimum": 1, "description": "comment: the comment this answers." },
            "for_user": { "type": "boolean", "description": "comment: it asks the user, and waits in their Inbox until answered." },
            "comment": { "type": "integer", "minimum": 1, "description": "resolve: the comment." },
            "resolved": { "type": "boolean", "description": "resolve: false reopens it (true by default)." },
            "key": { "type": "string", "description": "store_write: the key in the artifact's store." },
            "value": { "description": "store_write: any JSON value for `key` (at most 16 KB); null removes it." }
        },
        "required": ["action"]
    })
}

pub const USAGE: &str = "Call it with `action` set to `list`; `read` or `history` (with `slug`); `publish` \
(with `slug`, `title`, `kind`, and `content` or `path`); `pin`, `unpin`, `archive` or `restore` (with \
`slug`); `tag` (with `slug`, `tags`); `comment` (with `slug`, `text`, and `quote` or `reply_to`); `resolve` \
(with `slug`, `comment`); `store_read` (with `slug`); `store_write` (with `slug`, `key`, `value`).";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    List {
        #[serde(default)]
        archived: bool,
    },
    Read {
        slug: String,
        #[serde(default)]
        version: Option<u64>,
        #[serde(default)]
        line: Option<u32>,
        #[serde(default)]
        limit: Option<u32>,
    },
    History {
        slug: String,
    },
    Publish(Publish),
    Pin {
        slug: String,
    },
    Unpin {
        slug: String,
    },
    Archive {
        slug: String,
    },
    Restore {
        slug: String,
    },
    Tag {
        slug: String,
        tags: Vec<String>,
    },
    Comment {
        slug: String,
        text: String,
        #[serde(default)]
        version: Option<u64>,
        #[serde(default)]
        quote: Option<String>,
        #[serde(default)]
        occurrence: Option<u32>,
        #[serde(default)]
        reply_to: Option<u64>,
        #[serde(default)]
        for_user: bool,
    },
    Resolve {
        slug: String,
        comment: u64,
        #[serde(default)]
        resolved: Option<bool>,
    },
    // H1: the Artifact Studio's store
    StoreRead {
        slug: String,
    },
    StoreWrite {
        slug: String,
        key: String,
        #[serde(default)]
        value: Option<Value>,
    },
}

/// `publish`'s arguments.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Publish {
    pub slug: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    /// A file in the caller's checkout; the satellite uploads it.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub ref_path: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub end_line: Option<u32>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

impl Action {
    /// The anchor a `comment` names: its quote, or the whole document.
    pub fn anchor(quote: Option<String>, occurrence: Option<u32>) -> Anchor {
        match quote.filter(|q| !q.trim().is_empty()) {
            Some(quote) => Anchor::Text {
                quote,
                occurrence: occurrence.unwrap_or(0),
            },
            None => Anchor::Document,
        }
    }
}

/// Whether a call is a `publish` naming a file to upload, and the path it names: what the
/// satellite looks for before it forwards the call.
pub fn upload_path(tool: &str, arguments: &Value) -> Option<String> {
    (tool == NAME && arguments.get("action").and_then(Value::as_str) == Some("publish"))
        .then(|| arguments.get("path").and_then(Value::as_str).map(str::to_owned))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::parse;

    #[test]
    fn publish_and_comment_parse_and_a_path_is_seen_for_upload() {
        let call = json!({ "action": "publish", "slug": "shot", "kind": "image", "path": "out/shot.png" });
        assert_eq!(upload_path(NAME, &call).as_deref(), Some("out/shot.png"));
        assert_eq!(upload_path("project_memory", &call), None);
        let Ok(Action::Publish(publish)) = parse::<Action>(&call, USAGE) else {
            panic!("publish parses");
        };
        assert_eq!(publish.path.as_deref(), Some("out/shot.png"));
        let comment = json!({ "action": "comment", "slug": "plan", "text": "Why?", "quote": "ship it" });
        let Ok(Action::Comment {
            quote, occurrence, ..
        }) = parse::<Action>(&comment, USAGE)
        else {
            panic!("comment parses");
        };
        assert_eq!(
            Action::anchor(quote, occurrence),
            Anchor::Text {
                quote: "ship it".into(),
                occurrence: 0
            }
        );
        assert_eq!(Action::anchor(Some(" ".into()), None), Anchor::Document);
        assert!(parse::<Action>(&json!({ "action": "read" }), USAGE).is_err());
    }
}
