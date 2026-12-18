//! Transcript scenes for snapshots and tests, each folded from the updates a daemon would send.

use ftll_client::{Topic, Update};
use ftll_protocol::{
    FilePatch, ImagePart, ItemStatus, Run, RunStatus, Seq, StreamItem, ThreadSnapshot, ThreadStatus, Todo,
    TodoStatus, TokenUsage, TurnItem, TurnItemBody,
};
use serde_json::json;

use crate::app::State;

const THREAD: &str = "t-stream";

/// A run has started, before its first item reaches the transcript.
pub fn starting(s: &mut State) {
    Script::default()
        .run("r1", RunStatus::Running)
        .apply(s, "Stream replies into the transcript");
}

/// The first prompt has arrived. The agent has yet to answer it.
pub fn sent(s: &mut State) {
    Script::default()
        .run("r1", RunStatus::Running)
        .item(
            "u1",
            ItemStatus::Completed,
            user("Keep the cursor in view when the diff changes."),
        )
        .apply(s, "Port the diff view");
    let view = s.store.threads.get_mut(&THREAD.into()).unwrap();
    view.thread.machine = Some("Iris".into());
    view.thread.backend = "codex".into();
}

/// Builds one thread's items in order.
#[derive(Default)]
pub struct Script {
    items: Vec<TurnItem>,
    runs: Vec<Run>,
    clock: i64,
}

impl Script {
    pub fn run(&mut self, id: &str, status: RunStatus) -> &mut Self {
        self.runs.push(Run {
            login: None,
            id: id.into(),
            thread: THREAD.into(),
            status,
            started_at: crate::scenes::SCENE_EPOCH + self.clock,
            ended_at: (status != RunStatus::Running)
                .then_some(crate::scenes::SCENE_EPOCH + self.clock + 48_200),
        });
        self
    }

    /// An item of no run, as a fresh session's divider is.
    pub fn between(&mut self, id: &str, body: TurnItemBody) -> &mut Self {
        self.child(id, None, ItemStatus::Completed, body);
        if let Some(last) = self.items.last_mut() {
            last.run = None;
        }
        self
    }

    pub fn item(&mut self, id: &str, status: ItemStatus, body: TurnItemBody) -> &mut Self {
        self.child(id, None, status, body)
    }

    pub fn child(
        &mut self,
        id: &str,
        parent: Option<&str>,
        status: ItemStatus,
        body: TurnItemBody,
    ) -> &mut Self {
        let started = crate::scenes::SCENE_EPOCH + self.clock;
        self.clock += 1_350;
        self.items.push(TurnItem {
            id: id.into(),
            thread: THREAD.into(),
            run: self.runs.last().map(|r| r.id.clone()),
            ordinal: self.items.len() as u64,
            status,
            body,
            parent: parent.map(Into::into),
            started_at: Some(started),
            ended_at: (status != ItemStatus::Running).then_some(crate::scenes::SCENE_EPOCH + self.clock),
        });
        self
    }

    /// Opens the thread in `s` with these items, as its snapshot arriving, with every finished
    /// turn opened ([`open_turns`]): scenes and tests built this way are about the work.
    pub fn apply(&mut self, s: &mut State, title: &str) {
        self.apply_folded(s, title);
        open_turns(s);
    }

    /// [`Self::apply`] with finished turns left folded behind their heads, as a thread opens.
    pub fn apply_folded(&mut self, s: &mut State, title: &str) {
        let running = self.runs.iter().any(|r| r.status == RunStatus::Running);
        let status = if running {
            ThreadStatus::Running
        } else {
            ThreadStatus::Idle
        };
        let mut thread = crate::scenes::thread(THREAD, "p-ftll", title, status);
        thread.created_at = crate::scenes::SCENE_EPOCH;
        crate::scenes::projects_with_thread(s, thread.clone());
        s.select(thread.id.clone());
        s.apply(Update::Stream {
            topic: Topic::Thread(thread.id.clone()),
            item: StreamItem::Thread(ThreadSnapshot {
                seq: Seq(100),
                thread,
                runs: std::mem::take(&mut self.runs),
                items: std::mem::take(&mut self.items),
                log: None,
                queue: Vec::new(),
                usage: None,
                session_from: None,
                undelivered: Vec::new(),
            }),
        });
    }
}

/// Opens every finished turn of the open thread, as a user does to read its work: scenes about
/// tool calls, diffs and images show them rather than the turn's "Worked for" head.
pub fn open_turns(s: &mut State) {
    let Some(view) = s.thread() else { return };
    let keys: Vec<String> = view
        .runs
        .iter()
        .filter(|r| r.status != RunStatus::Running)
        .map(|r| super::timeline::turn_key(&r.id))
        .collect();
    s.transcript.expanded.extend(keys);
    s.transcript.timeline.invalidate();
    let view = s.selected.as_ref().and_then(|id| s.store.threads.get(id));
    s.transcript.sync(view);
}

pub fn user(text: &str) -> TurnItemBody {
    TurnItemBody::UserMessage {
        text: text.into(),
        attachments: Vec::new(),
    }
}

pub fn reply(text: &str) -> TurnItemBody {
    TurnItemBody::AssistantMessage {
        text: text.into(),
        streaming: false,
    }
}

pub fn tool(name: &str, input: serde_json::Value, output: &str) -> TurnItemBody {
    TurnItemBody::Tool {
        name: name.into(),
        input,
        output: Some(output.into()),
        images: vec![],
        metadata: serde_json::Value::Null,
    }
}

pub fn command(command: &str, output: &str, exit_code: Option<i32>) -> TurnItemBody {
    TurnItemBody::CommandExecution {
        command: command.into(),
        output: Some(output.into()),
        exit_code,
    }
}

pub const MARKDOWN: &str = r#"## Where deltas are joined

Streaming text is joined in **`crates/ftll-opencode/src/coalesce.rs`** before it reaches the daemon, so the UI sees *at most one* append per item every 33 ms. See [the pump](crates/ftll-opencode/src/pump.rs#L35) and [OpenCode's docs](https://opencode.ai/docs).

- [x] Join deltas for the same item
- [x] Keep order across items
- [ ] Flush on idle

| Stage | Owner | Cost per delta |
| --- | --- | --- |
| Mapper | `ftll-opencode` | O(1) |
| Coalescer | `ftll-opencode` | O(1) |
| Fold | `ftll-client` | O(1) |

> The UI never re-parses a whole reply: only the last block grows.

```rust
pub fn push(&mut self, event: BackendEvent) -> Vec<BackendEvent> {
    match (&mut self.held, &event.kind) {
        (Some(held), BackendEventKind::TextDelta { key, text }) if held.key == *key => {
            held.text.push_str(text);
            Vec::new()
        }
        _ => self.held.replace(event).into_iter().collect(),
    }
}
```

1. Open `src/main.rs:12` for the entry point.
2. Run `cargo test -p ftll-opencode`.
"#;

/// GFM, code blocks and file links.
pub fn markdown(s: &mut State) {
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item(
            "u1",
            ItemStatus::Completed,
            user("Where do streamed deltas get joined, and how should I read the code?"),
        )
        .item("a1", ItemStatus::Completed, reply(&format!("{MARKDOWN}\n<details>\n<summary>Full test output</summary>\n\n```\nrunning 4 tests\ntest coalesce::tests::a_delta_for_another_item_releases_the_first ... ok\ntest result: ok. 4 passed\n```\n</details>\n\n<details>\n<summary>Why 33 ms</summary>\n\nTwo frames at 60 Hz.\n</details>\n")));
    script.apply(s, "Markdown showcase");
    s.toggle("details-a1-1");
}

// N2: diagrams and math
const DIAGRAMS: &str = r#"The reconnect path, as the spine runs it:

```mermaid
flowchart LR
  A[SSE drops] --> B{Cursor saved?}
  B -->|yes| C[Resume from cursor]
  B -->|no| D[Full reconcile]
  C --> E[Fold events]
  D --> E
```

Coalescing waits at most $t_c = 33\,\text{ms}$, two frames at 60 Hz, so a burst of $n$ deltas costs

$$
\text{folds} = \left\lceil \frac{T}{t_c} \right\rceil \ll n
$$

instead of one fold per delta.
"#;

/// N2: a Mermaid flowchart and math, drawn natively.
pub fn diagrams(s: &mut State) {
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item(
            "u1",
            ItemStatus::Completed,
            user("Sketch how a dropped stream recovers, and what coalescing saves."),
        )
        .item("a1", ItemStatus::Completed, reply(DIAGRAMS));
    script.apply(s, "Diagrams and math");
}

/// N2: a passage of the reply selected, with the Quote toolbar over it.
pub fn quote(s: &mut State) {
    diagrams(s);
    s.store
        .threads
        .get_mut(&"t-stream".into())
        .unwrap()
        .thread
        .sidebar
        .can
        .fork = true;
    s.transcript.select_once = Some(("item-a1/b0".into(), 4.."The reconnect path".len()));
}

/// N2: after Quote, the passage waits in the composer as a chip.
pub fn quote_chip(s: &mut State) {
    diagrams(s);
    s.add_context(crate::composer::context::Source::Quote, "reconnect path".into());
}

pub const GENERATED_NAME: &str =
    "ftll-desktop-nightly-macos-arm64-2026-12-10-release-profile-with-debug-symbols.tar.zst";

pub fn long_message(s: &mut State) {
    Script::default()
        .run("r1", RunStatus::Completed)
        .item(
            "u1",
            ItemStatus::Completed,
            user(&format!("Can you check this generated name?\n\n{GENERATED_NAME}")),
        )
        .item(
            "a1",
            ItemStatus::Completed,
            reply("The filename wraps inside the transcript. Copying it preserves the original string."),
        )
        .apply(s, "Port the diff view");
}

/// S3: a pasted line with no break opportunity breaks anywhere inside the user's bubble.
pub fn long_line(s: &mut State) {
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item(
            "u1",
            ItemStatus::Completed,
            user(
                "Why does this fail? https://ci.example.com/runs/8f14e45fceea167a5a36dedd4bea2543e2f8b0c1d9a7f3b6e5d4c3b2a1908f7e6d5c4b3a29181716151413121110/attempts/3/logs/raw?download=false&step=integration-tests",
            ),
        )
        .item(
            "a1",
            ItemStatus::Completed,
            reply("The integration step timed out waiting for the relay to bind its port."),
        );
    script.apply(s, "A long line");
}

fn reads(script: &mut Script) {
    script
        .item(
            "t1",
            ItemStatus::Completed,
            tool(
                "read",
                json!({"path": "/work/proj/Cargo.toml", "limit": 5}),
                "1: [workspace]\n2: resolver = \"3\"",
            ),
        )
        .item(
            "t2",
            ItemStatus::Completed,
            tool(
                "grep",
                json!({"pattern": "println", "path": "/work/proj/src"}),
                "Found 1 matches\n/work/proj/src/main.rs:\n  Line 2:     println!(\"hello\");",
            ),
        )
        .item(
            "t3",
            ItemStatus::Completed,
            tool(
                "webfetch",
                json!({"url": "https://example.com"}),
                "This domain is for use in documentation examples.",
            ),
        )
        .item(
            "t4",
            ItemStatus::Completed,
            tool(
                "github_list_pull_requests",
                json!({"repo": "dan-myles/ftll", "state": "open"}),
                "[{\"number\": 2, \"title\": \"spine\"}]",
            ),
        )
        .item(
            "t5",
            ItemStatus::Failed,
            tool(
                "read",
                json!({"path": "/work/proj/missing.txt"}),
                "File not found: /work/proj/missing.txt",
            ),
        );
}

/// A turn's tool calls, one expanded, and a running command streaming output.
pub fn tools(s: &mut State) {
    let mut script = Script::default();
    script.run("r1", RunStatus::Running).item(
        "u1",
        ItemStatus::Completed,
        user("List the files and run the tests."),
    );
    reads(&mut script);
    script
        .item(
            "t6",
            ItemStatus::Completed,
            TurnItemBody::Tool {
                name: "execute".into(),
                input: json!({"code": "const out = {};\nfor (const q of [\"todo\", \"plan\"]) {\n  out[q] = (await search({ query: q })).items;\n}\nreturn out;"}),
                output: Some("{\"todo\":[],\"plan\":[]}".into()),
                images: vec![],
                metadata: json!({"toolCalls": [
                    {"tool": "search", "status": "completed", "input": {"query": "todo"}},
                    {"tool": "search", "status": "completed", "input": {"query": "plan"}}
                ]}),
            },
        )
        .item(
            "t7",
            ItemStatus::Running,
            TurnItemBody::CommandExecution {
                command: "cargo test --workspace".into(),
                output: Some("   Compiling ftll-protocol v0.0.1\n   Compiling ftll-client v0.0.1\n   Compiling ftll-ui v0.0.1\n    Finished `test` profile in 41.2s\n     Running unittests src/lib.rs\ntest thread::timeline::tests::visibility_modes_hide_tool_calls ... ok".into()),
                exit_code: None,
            },
        );
    script.apply(s, "Tool calls");
    s.toggle("tool-t6");
}

/// The same turn with more calls than fit, folded.
pub fn tools_folded(s: &mut State) {
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item("u1", ItemStatus::Completed, user("Look around the repo."));
    reads(&mut script);
    script
        .item(
            "t6",
            ItemStatus::Completed,
            command(
                "ls -la",
                "total 24\ndrwxr-xr-x  7 user  staff  224 .\n-rw-r--r--  1 user  staff 2826 Cargo.toml",
                Some(0),
            ),
        )
        .item(
            "t7",
            ItemStatus::Completed,
            command("git status --short", " M src/main.rs", Some(0)),
        )
        .item(
            "a1",
            ItemStatus::Completed,
            reply("The workspace has three crates and one modified file."),
        );
    script.apply(s, "Tool calls, folded");
}

pub const PATCH: &str = "Index: src/main.rs\n===================================================================\n--- src/main.rs\n+++ src/main.rs\n@@ -1,6 +1,8 @@\n use std::env;\n \n fn main() {\n-    println!(\"hello\");\n+    let name = env::args().nth(1).unwrap_or_else(|| \"world\".into());\n+    println!(\"hello, {name}\");\n+    std::process::exit(0);\n }\n";

/// An edit and a new file as inline diffs.
pub fn diff(s: &mut State) {
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item("u1", ItemStatus::Completed, user("Greet the name given on the command line, and add a changelog."))
        .item(
            "f1",
            ItemStatus::Completed,
            TurnItemBody::FileChange {
                path: "/work/proj/src/main.rs".into(),
                diffs: vec![FilePatch {
                    path: "src/main.rs".into(),
                    patch: PATCH.into(),
                    additions: 3,
                    deletions: 1,
                }],
            },
        )
        .item(
            "f2",
            ItemStatus::Completed,
            TurnItemBody::FileChange {
                path: "/work/proj/CHANGELOG.md".into(),
                diffs: vec![FilePatch {
                    path: "CHANGELOG.md".into(),
                    patch: "--- /dev/null\n+++ CHANGELOG.md\n@@ -0,0 +1,3 @@\n+# Changelog\n+\n+All notable changes to this project will be documented in this file.\n".into(),
                    additions: 3,
                    deletions: 0,
                }],
            },
        )
        .item("a1", ItemStatus::Completed, reply("Done: `src/main.rs` now greets the first argument, and `CHANGELOG.md` exists."));
    script.apply(s, "Inline diffs");
    // Its first file open, so the scene shows a diff.
    s.transcript.expanded.insert("file-f1-0".into());
    s.transcript.epoch += 1;
}

/// Reasoning finished and folded, finished and open, and streaming.
pub fn reasoning(s: &mut State) {
    let thought = "The user wants the coalescer explained. The pump owns a `Coalescer` and flushes it on a 33 ms tick.\n\nI should check whether a delta for another item releases the held one first, because order matters across items.\n\nThen read the tests to confirm.";
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Running)
        .item("u1", ItemStatus::Completed, user("How does the coalescer keep order?"))
        .item("r1a", ItemStatus::Completed, TurnItemBody::Reasoning { text: thought.into(), streaming: false })
        .item("r1b", ItemStatus::Completed, TurnItemBody::Reasoning { text: thought.into(), streaming: false })
        .item("a1", ItemStatus::Completed, reply("A delta for another item releases the held one first."))
        .item(
            "r1c",
            ItemStatus::Running,
            TurnItemBody::Reasoning {
                text: "Now the second question: what happens on reconnect?\nThe pump starts a fresh decoder and coalescer.\nAnything held is flushed before the stream ends".into(),
                streaming: true,
            },
        );
    script.apply(s, "Reasoning");
    s.toggle("reasoning-r1b");
}

/// A subagent's card holding its child session's work, and the plan beside it.
pub fn subagent(s: &mut State) {
    let mut script = Script::default();
    let todos = vec![
        Todo {
            content: "Run `ls -la && sleep 2 && echo done`".into(),
            status: TodoStatus::Completed,
        },
        Todo {
            content: "Write CHANGELOG.md with a short heading".into(),
            status: TodoStatus::InProgress,
        },
        Todo {
            content: "Read missing.txt".into(),
            status: TodoStatus::Pending,
        },
    ];
    script
        .run("r1", RunStatus::Running)
        .item("u1", ItemStatus::Completed, user("Have a subagent summarise the README while you plan the changelog."))
        .item("p1", ItemStatus::Completed, TurnItemBody::TodoList { todos })
        .item(
            "s1",
            ItemStatus::Completed,
            TurnItemBody::Subagent {
                session: "ses_child".into(),
                agent: "explore".into(),
                description: "Summarize README.md".into(),
                prompt: "Read /work/proj/README.md and summarise it in exactly one sentence.".into(),
                result: Some("The README describes a demo project called \"demo\" with the brief description \"A demo project.\"".into()),
            },
        )
        .child("c1", Some("s1"), ItemStatus::Completed, tool("read", json!({"path": "/work/proj/README.md"}), "1: # demo\n2:\n3: A demo project."))
        .child("c2", Some("s1"), ItemStatus::Completed, reply("The README describes a demo project called \"demo\"."))
        .item(
            "s2",
            ItemStatus::Running,
            TurnItemBody::Subagent {
                session: "ses_child2".into(),
                agent: "general".into(),
                description: "Draft release notes".into(),
                prompt: "Draft release notes from the last ten commits.".into(),
                result: None,
            },
        )
        .child("c3", Some("s2"), ItemStatus::Running, command("git log --oneline -10", "37ff207 docs: architecture", None));
    script.apply(s, "Subagents and plans");
    s.toggle("subagent-s1");
}

pub fn idle_compaction(s: &mut State) {
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item("u1", ItemStatus::Completed, user("Why did the replay test fail?"))
        .item(
            "a1",
            ItemStatus::Completed,
            reply("The reader skipped the event at the cursor. The test passes after the fix."),
        )
        .run("r2", RunStatus::Completed)
        .item(
            "k1",
            ItemStatus::Completed,
            TurnItemBody::Compaction {
                reason: "idle".into(),
                summary: Some(
                    "The replay reader now includes the event at the cursor. The test passes.".into(),
                ),
            },
        );
    script.apply_folded(s, "Replay at the cursor");
}

/// Errors, notices, compaction and how runs end.
pub fn dividers(s: &mut State) {
    let usage = TokenUsage {
        input: 5_712,
        output: 869,
        reasoning: 230,
        cache_read: 40_832,
        cache_write: 0,
        cost: 0.0,
    };
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item("u1", ItemStatus::Completed, user("Fix the failing test."))
        .item(
            "a1",
            ItemStatus::Completed,
            reply("Fixed: the fold skipped events at the cursor."),
        )
        .item("us1", ItemStatus::Completed, TurnItemBody::Usage { usage })
        .run("r2", RunStatus::Interrupted)
        .item("u2", ItemStatus::Completed, user("Now refactor the store."))
        .item(
            "n1",
            ItemStatus::Completed,
            TurnItemBody::SystemNotice {
                message: "Retrying (attempt 2): rate limited by the provider".into(),
            },
        )
        .item(
            "e1",
            ItemStatus::Failed,
            TurnItemBody::Error {
                message: "The provider returned HTTP 529: overloaded".into(),
            },
        )
        .run("r3", RunStatus::Completed)
        .item("u3", ItemStatus::Completed, user("Continue."))
        .item(
            "k1",
            ItemStatus::Completed,
            TurnItemBody::Compaction {
                reason: "auto".into(),
                summary: Some("We fixed the fold and started refactoring the store.".into()),
            },
        )
        .item(
            "a3",
            ItemStatus::Completed,
            reply("Picking up from the summary: the store refactor is next."),
        );
    script.apply_folded(s, "Errors and dividers");
}

/// The find bar with hits.
pub fn find(s: &mut State) {
    markdown(s);
    s.open_find();
    if let Some(find) = &mut s.transcript.find {
        find.query = rune::TextEdit::new("coalesce");
        let view = s.store.threads.get(&THREAD.into()).expect("the thread");
        let content = s.transcript.timeline.content;
        find.set_hits(
            super::find::search(view, "coalesce"),
            ("coalesce".into(), content),
        );
    }
    s.transcript.epoch += 1;
}

/// The same window at two widths. The title stays fixed, forcing the toolbar
/// onto a second line after the resize. These are image pixels, not UI points.
pub(crate) fn header_png(narrow: bool) -> Vec<u8> {
    let th = crate::theme::Theme::new(false);
    let mut pixels = vec![[0; 4]; 128 * 128];
    let mut block = |x: usize, y: usize, w: usize, h: usize, color: rune::Color| {
        let rgba = color.premul_srgb(1.).map(|c| (c * 255.).round() as u8);
        for row in y..y + h {
            let start = row * 128 + x;
            pixels[start..start + w].fill(rgba);
        }
    };
    let (x, w, bar) = if narrow { (23, 82, 45) } else { (6, 116, 26) };
    block(0, 0, 128, 128, th.bubble);
    block(x - 1, 12, w + 2, 104, th.ink3);
    block(x, 13, w, 102, th.base);
    block(x, 13, w, bar, th.raised);
    block(x, 13 + bar, w, 1, th.ink3);
    block(x + 7, 23, 54, 6, th.ink);
    let (tools, y) = if narrow { (x + 7, 40) } else { (x + w - 43, 21) };
    block(tools, y, 10, 10, th.ink3);
    block(tools + 15, y, 21, 10, th.action);
    for (row, width) in [w - 16, w - 30, w - 21, w / 2].into_iter().enumerate() {
        block(x + 8, 25 + bar + row * 10, width, 3, th.ink3);
    }
    rune::FramePixels {
        width: 128,
        height: 128,
        scale: 1.,
        rgba: pixels.into_flattened().into(),
    }
    .to_png()
    .expect("a 128×128 PNG")
}

/// The PNG as returned by OpenCode's read tool. Reuse it across stress-test rows.
pub fn header_uri() -> &'static str {
    use base64::Engine;
    static URI: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let data = base64::engine::general_purpose::STANDARD.encode(header_png(true));
        format!("data:image/png;base64,{data}")
    });
    &URI
}

/// A tool's image as a thumbnail.
pub fn images(s: &mut State) {
    let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    s.transcript.set_image_cache(cache);
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item(
            "u1",
            ItemStatus::Completed,
            user("What happens to the toolbar in header.png?"),
        )
        .item(
            "i1",
            ItemStatus::Completed,
            TurnItemBody::Tool {
                name: "read".into(),
                input: json!({"path": "/work/proj/header.png"}),
                output: Some("Image read successfully".into()),
                images: vec![ImagePart {
                    mime: "image/png".into(),
                    uri: header_uri().into(),
                    name: None,
                    size: None,
                }],
                metadata: serde_json::Value::Null,
            },
        )
        .item(
            "a1",
            ItemStatus::Completed,
            reply("The toolbar wraps onto a second line below the title."),
        );
    script.apply(s, "Images");
    // A snapshot draws one frame: start the thumbnail and let it finish first.
    s.transcript.images.thumbnail(header_uri());
    s.transcript.images.wait();
    s.transcript.images.poll();
}

// Images in messages (U6)
/// A message the user sent with two images and a file: the images as thumbnails.
pub fn sent_images(s: &mut State) {
    use ftll_protocol::{AttachmentKind, AttachmentMeta};
    let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    s.transcript.set_image_cache(cache);
    let image = |name: &str| AttachmentMeta {
        name: name.into(),
        kind: AttachmentKind::Image,
        size: Some(2_310),
        mime: Some("image/png".into()),
    };
    let mut script = Script::default();
    script
        .run("r1", RunStatus::Completed)
        .item(
            "u1",
            ItemStatus::Completed,
            TurnItemBody::UserMessage {
                text: "The header wraps on narrow windows. Here's before and after the resize.".into(),
                attachments: vec![
                    image("before.png"),
                    image("after.png"),
                    AttachmentMeta {
                        name: "layout.log".into(),
                        kind: AttachmentKind::File,
                        size: Some(812),
                        mime: Some("text/plain".into()),
                    },
                ],
            },
        )
        .item(
            "a1",
            ItemStatus::Completed,
            reply(
                "The title doesn't shrink, so the toolbar wraps under it. I'll let the title truncate first.",
            ),
        );
    script.apply(s, "Images");
    let item = "u1".into();
    for position in [0, 1] {
        s.transcript
            .images
            .sent_arrived(&item, position, Ok(header_png(position == 1).into()));
    }
    s.transcript.images.wait();
    s.transcript.images.poll();
}

/// A long thread: 2,000 items of every kind, for the frame budget.
pub fn stress(s: &mut State) {
    let mut script = Script::default();
    for turn in 0..250 {
        let run = format!("r{turn}");
        script.run(&run, RunStatus::Completed);
        let id = |n: &str| format!("{turn}-{n}");
        script
            .item(
                &id("u"),
                ItemStatus::Completed,
                user(&format!("Question {turn}: how does part {turn} work?")),
            )
            .item(
                &id("r"),
                ItemStatus::Completed,
                TurnItemBody::Reasoning {
                    text: "Reading the code first.\n\nThen the tests.".into(),
                    streaming: false,
                },
            )
            .item(
                &id("t1"),
                ItemStatus::Completed,
                tool(
                    "read",
                    json!({"path": format!("src/part{turn}.rs")}),
                    "1: fn part() {}",
                ),
            )
            .item(
                &id("t2"),
                ItemStatus::Completed,
                command("cargo test", "test result: ok. 12 passed", Some(0)),
            )
            .item(
                &id("t3"),
                ItemStatus::Completed,
                tool(
                    "grep",
                    json!({"pattern": "part", "path": "src"}),
                    "Found 3 matches",
                ),
            )
            .item(
                &id("f"),
                ItemStatus::Completed,
                TurnItemBody::FileChange {
                    path: format!("src/part{turn}.rs"),
                    diffs: vec![FilePatch {
                        path: format!("src/part{turn}.rs"),
                        patch: PATCH.into(),
                        additions: 3,
                        deletions: 1,
                    }],
                },
            )
            .item(&id("a"), ItemStatus::Completed, reply(MARKDOWN))
            .item(
                &id("us"),
                ItemStatus::Completed,
                TurnItemBody::Usage {
                    usage: TokenUsage {
                        input: 1200,
                        output: 300,
                        ..TokenUsage::default()
                    },
                },
            );
    }
    script.apply(s, "2,000 items");
}

/// A real run on `opencode/big-pickle` (`apps/daemon/tests/e2e_transcript.rs`), as its snapshot.
pub const REAL_RUN: &str = include_str!("fixtures/real-run.json");

/// That run, every item as the transcript draws it.
pub fn real_run(s: &mut State) {
    let snapshot: ThreadSnapshot = serde_json::from_str(REAL_RUN).expect("the fixture is a thread snapshot");
    open_snapshot(s, snapshot);
    open_turns(s);
    s.transcript
        .expanded
        .insert(format!("tool-{}", s.thread().expect("the thread").items[2].id));
}

/// Opens a thread as `snapshot` has it.
pub fn open_snapshot(s: &mut State, snapshot: ThreadSnapshot) {
    crate::scenes::projects(s);
    let thread = snapshot.thread.id.clone();
    s.select(thread.clone());
    s.apply(Update::Stream {
        topic: Topic::Thread(thread),
        item: StreamItem::Thread(snapshot),
    });
}

/// Follow the same search from an expanded thought to a command's output.
/// Both disclosures start closed and remain available after leaving Find.
pub fn reading(s: &mut State) {
    use crate::motion::{Feed, Step};
    Script::default()
        .run("r1", RunStatus::Completed)
        .item(
            "u1",
            ItemStatus::Completed,
            user("Check how the decoder resumes after a reconnect."),
        )
        .item(
            "r",
            ItemStatus::Completed,
            TurnItemBody::Reasoning {
                text: "The test should cover the last received event.".into(),
                streaming: false,
            },
        )
        .item(
            "c",
            ItemStatus::Completed,
            command("cargo test resume", "test reconnect ... ok", Some(0)),
        )
        .item(
            "a",
            ItemStatus::Completed,
            reply("The decoder picks up at the next event."),
        )
        .apply(s, "Resume the decoder");
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(|s| s.toggle("reasoning-r"))),
        (1.6, Step::Act(|s| s.toggle("reasoning-r"))),
        (2.2, Step::Act(|s| s.toggle("tool-c"))),
        (3.4, Step::Act(|s| s.toggle("tool-c"))),
        (4.0, Step::Act(State::open_find)),
        (
            4.6,
            Step::Act(|s| s.transcript.find.as_mut().unwrap().query = rune::TextEdit::new("reconnect")),
        ),
        (5.2, Step::Act(|s| s.find_step(false, &mut rune::Tx::default()))),
        (5.9, Step::Act(|s| s.find_step(false, &mut rune::Tx::default()))),
        (6.6, Step::Act(State::close_find)),
        (7.3, Step::Act(|s| s.toggle("turn-r1"))),
    ]));
}
