//! The activity log: a turn's tool calls as one line each (what, on what, how it went, how long),
//! grouped per turn, each expanding to its input and output. A running command shows the tail of
//! its output as it streams.

use crate::i18n::Translate;
use ftll_protocol::{ItemStatus, TurnItem, TurnItemBody, TurnItemId};
use rune::{El, col, row};
use serde_json::Value;

use super::{images, markdown, output, timeline};
use crate::app::State;
use crate::sidebar::projects::chevron;
use crate::theme::{Status, Theme, glass, icon, motion, parts, radius, size, space, text};

/// Output lines a running command shows, and an expanded call shows before scrolling.
const LIVE_TAIL: usize = 6;
/// A line of the live tail is cut at this many characters.
const TAIL_LINE: usize = 400;
/// How far a call's details sit in: past its mark, under its verb.
pub const DETAIL_INDENT: f32 = space::X5;

/// How one call reads in the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub verb: &'static str,
    pub alternate: &'static str,
    pub detail: String,
}

fn str_in<'a>(input: &'a Value, fields: &[&str]) -> Option<&'a str> {
    fields.iter().find_map(|f| input.get(f).and_then(Value::as_str))
}

/// What a call did, from its name and input. Keep both tenses so the command
/// can hold its position when the call finishes, in either language.
fn describe_in(language: crate::theme::Language, item: &TurnItem) -> Line {
    let line = |running, done, detail| {
        let (verb, alternate) = if item.status == ItemStatus::Running {
            (running, done)
        } else {
            (done, running)
        };
        Line {
            verb,
            alternate,
            detail,
        }
    };
    match &item.body {
        TurnItemBody::CommandExecution { command, .. } => line(
            "Running",
            "Ran",
            command.lines().next().unwrap_or_default().to_owned(),
        ),
        TurnItemBody::Tool { name, input, .. } => {
            let detail = |fields: &[&str]| str_in(input, fields).unwrap_or_default().to_owned();
            match name.as_str() {
                "read" | "view" => line("Reading", "Read", detail(&["path", "filePath", "file_path"])),
                "grep" | "search" => {
                    let pattern = detail(&["pattern", "query"]);
                    let path = detail(&["path", "include"]);
                    line(
                        "Searching",
                        "Searched",
                        if path.is_empty() {
                            pattern
                        } else {
                            localized!(language, "{pattern}  in {path}", "{pattern}  en {path}")
                        },
                    )
                }
                "glob" | "list" | "ls" => line("Listing", "Listed", detail(&["pattern", "path"])),
                "webfetch" | "fetch" => line("Fetching", "Fetched", detail(&["url"])),
                "websearch" | "codesearch" => {
                    line("Searching the web", "Searched the web", detail(&["query"]))
                }
                "execute" => {
                    let calls = item_calls(&item.body);
                    line(
                        "Running code",
                        "Ran code",
                        match calls {
                            0 => String::new(),
                            1 => language.tr("1 call").into(),
                            n => localized!(language, "{n} calls", "{n} llamadas"),
                        },
                    )
                }
                "skill" => line("Loading skill", "Loaded skill", detail(&["id", "name"])),
                "question" => line("Asking", "Asked", detail(&["question"])),
                other => match other.split_once('_') {
                    Some((server, tool)) if !server.is_empty() && !tool.is_empty() => {
                        line("Calling", "Called", format!("{server} › {tool}"))
                    }
                    _ => line("Using", "Used", other.to_owned()),
                },
            }
        }
        _ => line("", "", String::new()),
    }
}

fn item_calls(body: &TurnItemBody) -> usize {
    match body {
        TurnItemBody::Tool { metadata, .. } => metadata
            .get("toolCalls")
            .and_then(Value::as_array)
            .map_or(0, Vec::len),
        _ => 0,
    }
}

/// `850ms`, `4.2s`, `3m 12s`.
pub fn duration(item: &TurnItem) -> Option<String> {
    let ms = item.ended_at? - item.started_at?;
    Some(format_ms(ms.max(0)))
}

pub fn format_ms(ms: i64) -> String {
    match ms {
        ..1_000 => format!("{ms}ms"),
        1_000..60_000 => format!("{:.1}s", ms as f64 / 1000.0),
        _ => format!("{}m {}s", ms / 60_000, (ms % 60_000) / 1000),
    }
}

fn status(item: &TurnItem) -> Status {
    match (&item.body, item.status) {
        (TurnItemBody::ApprovalRequest { decision: None, .. }, ItemStatus::Running) => Status::Waiting,
        (_, ItemStatus::Running) => Status::Running,
        (_, ItemStatus::Completed) => Status::Done,
        (_, ItemStatus::Failed) => Status::Failed,
    }
}

/// What kind of call `item` is, as an icon: a terminal for a command, a page for a read, a lens
/// for a search. Icons name kinds; state is a pixel mark ([`lead`]).
fn kind(item: &TurnItem) -> &'static rune::Icon {
    match &item.body {
        TurnItemBody::CommandExecution { .. } => &icon::TERMINAL,
        TurnItemBody::FileChange { .. } => &icon::FILE_DIFF,
        TurnItemBody::Tool { name, .. } => match name.as_str() {
            "read" | "view" => &icon::FILE_TEXT,
            "grep" | "search" => &icon::SEARCH,
            "glob" | "list" | "ls" => &icon::FILE_SEARCH,
            "webfetch" | "fetch" | "websearch" | "codesearch" => &icon::GLOBE,
            _ => &icon::WRENCH,
        },
        _ => &icon::WRENCH,
    }
}

/// What leads a call's line: its pixel mark while it runs, waits on you or after it failed; once
/// it is done, the quiet icon of its kind.
fn lead(th: &Theme, item: &TurnItem, status: Status) -> El {
    let slot = rune::el().size(icon::SMALL, icon::SMALL).center();
    match status {
        Status::Done => slot.child(icon::small(kind(item), th.ink3)),
        Status::Running => slot.child(parts::lamp(th, parts::Lamp::Live, 7.).key("running-lamp")),
        _ => slot.child(parts::mark(th, status)),
    }
}

/// `text` with paths inside the thread's workspace written from it: OpenCode names files by their
/// absolute path, so a worktree thread's lines read `~/.ftll/satellite/worktrees/<project>/<thread>/…`
/// before the part the user knows. One map lookup; a thread whose status hasn't come yet keeps
/// the full path.
pub fn in_workspace(s: &State, item: &TurnItem, text: &str) -> String {
    let Some(root) = s
        .store
        .git
        .get(&item.thread)
        .map(|status| status.workspace.trim_end_matches('/'))
        .filter(|root| !root.is_empty())
    else {
        return text.to_owned();
    };
    if !text.contains(root) {
        return text.to_owned();
    }
    let inside = text.replace(&format!("{root}/"), "");
    // The folder itself, alone or at the end.
    if inside == root { ".".to_owned() } else { inside }
}

/// One call's line: its pixel mark or kind, the verb, the target in mono, how long it took. `toggle` is
/// the expansion key a press flips, when it has more to show.
pub fn line_row(
    s: &State,
    th: &Theme,
    item: &TurnItem,
    [verb, alternate]: [&str; 2],
    detail: &str,
    toggle: Option<String>,
) -> El {
    let open = toggle.as_ref().is_some_and(|k| s.transcript.is_expanded(k));
    let detail = &in_workspace(s, item, detail);
    let status = status(item);
    let active = matches!(status, Status::Running | Status::Waiting);
    let width = |word| rune::text::measure(word, &[], th.text(text::ACTIVITY), None).0;
    let mut line = row()
        .key(format!("line-{}", item.id))
        .w_full()
        .h(47.)
        .border_sides(glass::TOP, th.line)
        .gap(10.)
        .center_y()
        .child(lead(th, item, status))
        .child(motion::words(
            th,
            text::line(th, verb.to_owned(), text::ACTIVITY)
                .key(format!("line-{}-verb", item.id))
                .w(width(verb).max(width(alternate)).ceil())
                .color(if active { th.status(status) } else { th.ink }),
        ))
        // The target follows its verb as one line: what, then on what, in mono.
        .child(
            text::clipped(th, detail.to_owned(), text::TURN_META)
                .key(format!("line-{}-detail", item.id))
                // The mark says it failed; the path stays readable.
                .color(th.ink3)
                .shrink(),
        )
        .child(rune::el().grow(1.0))
        .children(duration(item).map(|d| text::line(th, d, text::TURN_META).color(th.ink3)));
    if let Some(key) = toggle {
        let anchor = format!("line-{}", item.id);
        line = motion::hover(
            line.role("button")
                .expanded(open)
                .label(format!("{verb} {detail}"))
                .focusable(true)
                .hit(),
            th.hover,
        )
        .press_fill(th.select)
        .child(motion::swap("tool-chevron", open, chevron(th, open)))
        .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| {
            tx.keep_on_screen(anchor.clone());
            s.toggle(&key);
        });
    }
    line
}

/// The fold control of a long run of calls: how many earlier calls are folded, or "Show fewer".
pub fn fold(th: &Theme, first: &TurnItemId, hidden: usize) -> El {
    let key = timeline::fold_key(first);
    let label = match hidden {
        0 => th.tr("Show fewer tool calls").to_owned(),
        1 => th.tr("1 earlier tool call").to_owned(),
        n => localized!(th, "{n} earlier tool calls", "{n} llamadas anteriores"),
    };
    motion::hover(
        row()
            .key(format!("fold-tools-{first}"))
            .role("button")
            .label(label.clone())
            .focusable(true)
            .hit()
            .h(size::TOOL_LINE)
            .px(space::X1)
            .ml(-space::X1)
            .center_y()
            .gap(space::X2)
            .radius(radius::CHIP),
        th.hover,
    )
    .press_fill(th.select)
    .expanded(hidden == 0)
    .child(motion::swap(
        "fold-chevron",
        hidden == 0,
        chevron(th, hidden == 0),
    ))
    .child(motion::words(
        th,
        text::line(th, label, text::UI)
            .key(format!("fold-count-{hidden}"))
            .color(th.ink3),
    ))
    .on_press(move |s: &mut State| s.toggle(&key))
}

/// One call: its line, the live tail of a running command, and its details when expanded.
pub fn call(s: &State, th: &Theme, item: &TurnItem) -> El {
    let line = describe_in(th.language, item);
    let toggle = format!("tool-{}", item.id);
    let open = s.transcript.is_expanded(&toggle);
    let mut el = col().key(format!("item-{}", item.id)).w_full().child(line_row(
        s,
        th,
        item,
        [th.tr(line.verb), th.tr(line.alternate)],
        &line.detail,
        Some(toggle),
    ));
    if open {
        el = el.child(motion::screen(details(s, th, item)));
    } else if let TurnItemBody::CommandExecution {
        output: Some(output), ..
    } = &item.body
        && item.status == ItemStatus::Running
    {
        el = el.child(output_block(th, &tail(output, LIVE_TAIL), "live"));
    }
    if let TurnItemBody::Tool { images: shown, .. } = &item.body
        && !shown.is_empty()
    {
        el = el.child(images::strip(s, th, item.id.as_str(), shown));
    }
    el
}

/// The last `lines` lines of `text`, each cut to [`TAIL_LINE`] characters. Reads only the end.
pub(super) fn tail(text: &str, lines: usize) -> String {
    let mut out: Vec<String> = text
        .trim_end()
        .rsplit('\n')
        .take(lines)
        .map(|line| match line.char_indices().nth(TAIL_LINE) {
            Some((cut, _)) => format!("{}…", &line[..cut]),
            None => line.to_owned(),
        })
        .collect();
    out.reverse();
    out.join("\n")
}

fn output_block(th: &Theme, output: &str, key: &str) -> El {
    glass::well(
        th,
        col().key(key.to_owned()),
        ftll_design::theme::brand::RADIUS_FIELD,
    )
    .w_full()
    .px(space::X4)
    .py(14.)
    .child(
        text::para(th, output.to_owned(), ftll_design::theme::brand::CODE)
            .color(th.ink)
            .wrap_anywhere()
            .selectable(true),
    )
}

fn details(s: &State, th: &Theme, item: &TurnItem) -> El {
    // What a call did hangs under its line on a hairline from its icon, as a subagent's work
    // hangs under its card.
    let mut box_ = col()
        .key("details")
        .w_full()
        .gap(space::X2)
        .pt(space::X1)
        .pb(space::X2)
        .child(
            rune::el()
                .pin(Some(icon::SMALL / 2.0 - 0.5), Some(0.0), None, Some(space::X2))
                .w(1.0)
                .fill(th.line),
        );
    match &item.body {
        TurnItemBody::CommandExecution {
            command,
            output,
            exit_code,
        } => {
            box_ = box_.child(output_block(th, &format!("$ {command}"), "command"));
            if let Some(output) = output {
                box_ = box_.child(output::view(s, th, item, output));
            }
            if let Some(code) = exit_code.filter(|c| *c != 0) {
                box_ = box_.child(
                    text::line(th, localized!(th, "exit {code}", "salida {code}"), text::CODE)
                        .color(th.fail)
                        .ml(DETAIL_INDENT),
                );
            }
        }
        TurnItemBody::Tool {
            name,
            input,
            output,
            metadata,
            ..
        } => {
            if name == "execute"
                && let Some(code) = input.get("code").and_then(Value::as_str)
            {
                let fenced = format!("```js\n{code}\n```");
                box_ = box_.child(
                    col()
                        .w_full()
                        .pl(DETAIL_INDENT)
                        .child(markdown::view(th, &fenced, false, None)),
                );
                if let Some(calls) = metadata.get("toolCalls").and_then(Value::as_array) {
                    for (n, nested) in calls.iter().enumerate() {
                        let tool = nested.get("tool").and_then(Value::as_str).unwrap_or("tool");
                        let status = match nested.get("status").and_then(Value::as_str) {
                            Some("completed" | "success") => Some(Status::Done),
                            Some("error" | "failed") => Some(Status::Failed),
                            Some("running") => Some(Status::Running),
                            Some("pending") => Some(Status::Idle),
                            _ => None,
                        };
                        let args = nested.get("input").map(Value::to_string).unwrap_or_default();
                        // Each call the code made, as a quiet line: the tool, its input in mono,
                        // and how it ended at the right.
                        box_ = box_.child(
                            row()
                                .key(format!("nested-{n}"))
                                .w_full()
                                .pl(DETAIL_INDENT)
                                .gap(space::X2)
                                .center_y()
                                .child(text::line(th, tool.to_owned(), text::UI).color(th.ink2))
                                .child(text::clipped(th, args, text::CODE).color(th.ink3).shrink())
                                .child(rune::el().grow(1.0))
                                .children(status.map(|state| parts::mark(th, state))),
                        );
                    }
                }
            } else if !input.is_null() {
                let pretty = serde_json::to_string_pretty(input).unwrap_or_default();
                box_ = box_.child(output_block(th, &pretty, "input"));
            }
            if let Some(output) = output {
                box_ = box_.child(output::view(s, th, item, output));
            }
        }
        _ => {}
    }
    let _ = s;
    box_
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn tool(name: &str, input: Value, status: ItemStatus) -> TurnItem {
        TurnItem {
            id: "i".into(),
            thread: "t".into(),
            run: None,
            ordinal: 0,
            status,
            body: TurnItemBody::Tool {
                name: name.into(),
                input,
                output: None,
                images: vec![],
                metadata: Value::Null,
            },
            parent: None,
            started_at: Some(1_000),
            ended_at: Some(5_200),
        }
    }

    fn describe(item: &TurnItem) -> (&'static str, String) {
        let line = describe_in(crate::theme::Language::English, item);
        (line.verb, line.detail)
    }

    #[test]
    fn opencode_tools_read_as_sentences() {
        let done = ItemStatus::Completed;
        assert_eq!(
            describe(&tool("read", json!({"path": "src/a.rs"}), done)),
            ("Read", "src/a.rs".into())
        );
        assert_eq!(
            describe(&tool("read", json!({"path": "src/a.rs"}), ItemStatus::Running)),
            ("Reading", "src/a.rs".into())
        );
        assert_eq!(
            describe(&tool("grep", json!({"pattern": "fn main", "path": "src"}), done)),
            ("Searched", "fn main  in src".into())
        );
        assert_eq!(
            describe(&tool("webfetch", json!({"url": "https://example.com"}), done)),
            ("Fetched", "https://example.com".into())
        );
        assert_eq!(
            describe(&tool("github_create_issue", json!({}), done)),
            ("Called", "github › create_issue".into())
        );
        assert_eq!(
            describe(&tool("mystery", json!({}), done)),
            ("Used", "mystery".into())
        );
    }

    #[test]
    fn durations_read_at_a_glance() {
        assert_eq!(
            duration(&tool("read", Value::Null, ItemStatus::Completed)).as_deref(),
            Some("4.2s")
        );
        assert_eq!(format_ms(850), "850ms");
        assert_eq!(format_ms(192_000), "3m 12s");
    }

    #[test]
    fn the_live_tail_reads_only_the_end_and_shown_output_is_capped() {
        let text = (1..=10).map(|n| n.to_string()).collect::<Vec<_>>().join("\n");
        assert_eq!(tail(&text, 3), "8\n9\n10");
        let long = format!("{}\nend", "x".repeat(10_000));
        assert_eq!(
            tail(&long, 2).chars().count(),
            TAIL_LINE + 1 + 4,
            "a huge line is cut in the tail"
        );
    }
}
