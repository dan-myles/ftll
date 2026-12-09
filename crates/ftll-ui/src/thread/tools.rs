//! The activity log: a turn's tool calls as one line each (what, on what, how it went, how long),
//! grouped per turn, each expanding to its input and output. A running command shows the tail of
//! its output as it streams.

use ftll_protocol::{ItemStatus, TurnItem, TurnItemBody, TurnItemId};
use rune::tok::{radius, type_};
use rune::{El, col, row, text};
use serde_json::Value;

use super::{images, markdown, output, timeline};
use crate::app::State;
use crate::theme::{self, Palette};

/// A group longer than this shows its last few calls and folds the rest.
/// Output lines a running command shows, and an expanded call shows before scrolling.
const LIVE_TAIL: usize = 6;
/// A line of the live tail is cut at this many characters.
const TAIL_LINE: usize = 400;

/// How one call reads in the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub verb: &'static str,
    pub detail: String,
}

fn str_in<'a>(input: &'a Value, fields: &[&str]) -> Option<&'a str> {
    fields.iter().find_map(|f| input.get(f).and_then(Value::as_str))
}

/// The present or past verb for a call, by status.
fn tense(status: ItemStatus, running: &'static str, done: &'static str) -> &'static str {
    if status == ItemStatus::Running {
        running
    } else {
        done
    }
}

/// What a call did, from its name and input. OpenCode's own tools read as sentences; MCP tools
/// (`server_tool`) name their server.
pub fn describe(item: &TurnItem) -> Line {
    let status = item.status;
    match &item.body {
        TurnItemBody::CommandExecution { command, .. } => Line {
            verb: tense(status, "Running", "Ran"),
            detail: command.lines().next().unwrap_or_default().to_owned(),
        },
        TurnItemBody::Tool { name, input, .. } => {
            let detail = |fields: &[&str]| str_in(input, fields).unwrap_or_default().to_owned();
            match name.as_str() {
                "read" | "view" => Line {
                    verb: tense(status, "Reading", "Read"),
                    detail: detail(&["path", "filePath", "file_path"]),
                },
                "grep" | "search" => {
                    let pattern = detail(&["pattern", "query"]);
                    let path = detail(&["path", "include"]);
                    Line {
                        verb: tense(status, "Searching", "Searched"),
                        detail: if path.is_empty() {
                            pattern
                        } else {
                            format!("{pattern}  in {path}")
                        },
                    }
                }
                "glob" | "list" | "ls" => Line {
                    verb: tense(status, "Listing", "Listed"),
                    detail: detail(&["pattern", "path"]),
                },
                "webfetch" | "fetch" => Line {
                    verb: tense(status, "Fetching", "Fetched"),
                    detail: detail(&["url"]),
                },
                "websearch" | "codesearch" => Line {
                    verb: tense(status, "Searching the web", "Searched the web"),
                    detail: detail(&["query"]),
                },
                "execute" => {
                    let calls = item_calls(&item.body);
                    Line {
                        verb: tense(status, "Running code", "Ran code"),
                        detail: match calls {
                            0 => String::new(),
                            1 => "1 call".into(),
                            n => format!("{n} calls"),
                        },
                    }
                }
                "skill" => Line {
                    verb: tense(status, "Loading skill", "Loaded skill"),
                    detail: detail(&["id", "name"]),
                },
                "question" => Line {
                    verb: tense(status, "Asking", "Asked"),
                    detail: detail(&["question"]),
                },
                other => match other.split_once('_') {
                    Some((server, tool)) if !server.is_empty() && !tool.is_empty() => Line {
                        verb: tense(status, "Calling", "Called"),
                        detail: format!("{server} › {tool}"),
                    },
                    _ => Line {
                        verb: tense(status, "Using", "Used"),
                        detail: other.to_owned(),
                    },
                },
            }
        }
        _ => Line {
            verb: "",
            detail: String::new(),
        },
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

fn status_color(p: &Palette, status: ItemStatus) -> rune::Color {
    match status {
        ItemStatus::Running => p.running,
        ItemStatus::Completed => p.control,
        ItemStatus::Failed => p.danger,
    }
}

/// One call's line. `toggle` is the expansion key a press flips, when it has more to show.
pub fn line_row(
    s: &State,
    p: &Palette,
    item: &TurnItem,
    verb: &str,
    detail: &str,
    toggle: Option<String>,
) -> El {
    let open = toggle.as_ref().is_some_and(|k| s.transcript.is_expanded(k));
    let mut line = row()
        .key(format!("line-{}", item.id))
        .w_full()
        .h(26.0)
        .px(6.0)
        .gap(8.0)
        .center_y()
        .radius(radius::SM)
        .child(theme::dot(status_color(p, item.status)))
        .child(text(verb.to_owned()).font(type_::LABEL).color(p.muted).nowrap())
        .child(
            text(detail.to_owned())
                .font(type_::LABEL.mono())
                .color(if item.status == ItemStatus::Failed {
                    p.danger
                } else {
                    p.text
                })
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .children(duration(item).map(|d| text(d).font(type_::LABEL).color(p.muted).nowrap()));
    if let Some(key) = toggle {
        line = line
            .role("button")
            .label(format!("{verb} {detail}"))
            .focusable(true)
            .hover_fill(p.hover)
            .child(
                text(if open { "▾" } else { "▸" })
                    .font(type_::LABEL)
                    .color(p.muted),
            )
            .on_press(move |s: &mut State| s.toggle(&key));
    }
    line
}

/// The fold control of a long run of calls: how many earlier calls are folded, or "Show fewer".
pub fn fold(p: &Palette, first: &TurnItemId, hidden: usize) -> El {
    let key = timeline::fold_key(first);
    let label = match hidden {
        0 => "Show fewer tool calls".to_owned(),
        1 => "1 earlier tool call".to_owned(),
        n => format!("{n} earlier tool calls"),
    };
    row()
        .key(format!("fold-tools-{first}"))
        .role("button")
        .label(label.clone())
        .focusable(true)
        .h(24.0)
        .px(6.0)
        .center_y()
        .gap(8.0)
        .radius(radius::SM)
        .hover_fill(p.hover)
        .child(text(label).font(type_::LABEL).color(p.muted))
        .child(
            text(if hidden == 0 { "▾" } else { "▸" })
                .font(type_::LABEL)
                .color(p.muted),
        )
        .on_press(move |s: &mut State| s.toggle(&key))
}

/// One call: its line, the live tail of a running command, and its details when expanded.
pub fn call(s: &State, p: &Palette, item: &TurnItem) -> El {
    let line = describe(item);
    let toggle = format!("tool-{}", item.id);
    let open = s.transcript.is_expanded(&toggle);
    let mut el = col().key(format!("item-{}", item.id)).w_full().child(line_row(
        s,
        p,
        item,
        line.verb,
        &line.detail,
        Some(toggle),
    ));
    if open {
        el = el.child(details(s, p, item));
    } else if let TurnItemBody::CommandExecution {
        output: Some(output), ..
    } = &item.body
        && item.status == ItemStatus::Running
    {
        el = el.child(output_block(p, &tail(output, LIVE_TAIL), "live"));
    }
    if let TurnItemBody::Tool { images: shown, .. } = &item.body
        && !shown.is_empty()
    {
        el = el.child(images::strip(s, p, item.id.as_str(), shown));
    }
    el
}

/// The last `lines` lines of `text`, each cut to [`TAIL_LINE`] characters. Reads only the end.
fn tail(text: &str, lines: usize) -> String {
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

fn output_block(p: &Palette, output: &str, key: &str) -> El {
    col().key(key.to_owned()).w_full().pl(22.0).child(
        col()
            .w_full()
            .px(10.0)
            .py(6.0)
            .radius(radius::SM)
            .fill(p.card)
            .child(
                text(output.to_owned())
                    .font(type_::LABEL.mono())
                    .color(p.muted)
                    .wrap()
                    .selectable(true),
            ),
    )
}

fn details(s: &State, p: &Palette, item: &TurnItem) -> El {
    let mut box_ = col().key("details").w_full().gap(6.0).pb(4.0);
    match &item.body {
        TurnItemBody::CommandExecution {
            command,
            output,
            exit_code,
        } => {
            box_ = box_.child(output_block(p, &format!("$ {command}"), "command"));
            if let Some(output) = output {
                box_ = box_.child(output::view(s, p, item, output));
            }
            if let Some(code) = exit_code.filter(|c| *c != 0) {
                box_ = box_.child(
                    text(format!("exit {code}"))
                        .font(type_::LABEL.mono())
                        .color(p.danger)
                        .ml(22.0),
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
                        .pl(22.0)
                        .child(markdown::view(p, &fenced, false, None)),
                );
                if let Some(calls) = metadata.get("toolCalls").and_then(Value::as_array) {
                    for (n, nested) in calls.iter().enumerate() {
                        let tool = nested.get("tool").and_then(Value::as_str).unwrap_or("tool");
                        let state = nested.get("status").and_then(Value::as_str).unwrap_or_default();
                        let args = nested.get("input").map(Value::to_string).unwrap_or_default();
                        box_ = box_.child(
                            text(format!("{tool}({args})  {state}"))
                                .key(format!("nested-{n}"))
                                .font(type_::LABEL.mono())
                                .color(p.muted)
                                .truncate()
                                .ml(22.0),
                        );
                    }
                }
            } else if !input.is_null() {
                let pretty = serde_json::to_string_pretty(input).unwrap_or_default();
                box_ = box_.child(output_block(p, &pretty, "input"));
            }
            if let Some(output) = output {
                box_ = box_.child(output::view(s, p, item, output));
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

    fn line(verb: &'static str, detail: &str) -> Line {
        Line {
            verb,
            detail: detail.into(),
        }
    }

    #[test]
    fn opencode_tools_read_as_sentences() {
        let done = ItemStatus::Completed;
        assert_eq!(
            describe(&tool("read", json!({"path": "src/a.rs"}), done)),
            line("Read", "src/a.rs")
        );
        assert_eq!(
            describe(&tool("read", json!({"path": "src/a.rs"}), ItemStatus::Running)),
            line("Reading", "src/a.rs")
        );
        assert_eq!(
            describe(&tool("grep", json!({"pattern": "fn main", "path": "src"}), done)),
            line("Searched", "fn main  in src")
        );
        assert_eq!(
            describe(&tool("webfetch", json!({"url": "https://example.com"}), done)),
            line("Fetched", "https://example.com")
        );
        assert_eq!(
            describe(&tool("github_create_issue", json!({}), done)),
            line("Called", "github › create_issue")
        );
        assert_eq!(
            describe(&tool("mystery", json!({}), done)),
            line("Used", "mystery")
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
