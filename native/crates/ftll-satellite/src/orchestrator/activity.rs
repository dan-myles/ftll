//! One short line per running thread on the shell stream. Keep only open items and their
//! public labels. A tool can finish while another is running, in either order.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use ftll_backend::Backend;
use ftll_protocol::{Event, ItemStatus, RunId, ThreadId, ThreadStatus, TurnItemBody};
use tokio::sync::Notify;
use tokio::time::Instant;

use super::{Batch, Inner, Live, Orchestrator};

const INTERVAL: Duration = Duration::from_secs(1);

fn file(verb: &str, path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    if path.contains("://")
        || name.is_empty()
        || matches!(name, "." | "..")
        || !name.chars().all(|c| c.is_alphanumeric() || "._-".contains(c))
    {
        return verb.to_owned();
    }
    let mut line = format!("{verb} ");
    line.extend(name.chars().take(60 - line.len()));
    line
}

/// Never copy a shell argument, assignment or arbitrary executable into the thread list.
fn command_line(command: &str) -> String {
    let mut words = command.split_ascii_whitespace();
    let program = words.next().unwrap_or_default();
    match (program, words.next()) {
        ("cargo", Some(task @ ("test" | "build" | "check" | "clippy" | "fmt" | "run" | "lint")))
        | ("git", Some(task @ ("diff" | "log" | "status" | "show" | "fetch")))
        | ("npm" | "bun" | "pnpm" | "yarn", Some(task @ ("test" | "build" | "install" | "run"))) => {
            format!("Running {program} {task}")
        }
        (
            "cargo" | "git" | "npm" | "bun" | "pnpm" | "yarn" | "make" | "go" | "node" | "python" | "python3"
            | "rg" | "rustc",
            _,
        ) => format!("Running {program}"),
        _ => "Running".into(),
    }
}

fn line(body: &TurnItemBody) -> Option<String> {
    Some(match body {
        TurnItemBody::AssistantMessage { .. } => "Writing".into(),
        TurnItemBody::Reasoning { .. } => "Thinking".into(),
        TurnItemBody::CommandExecution { command, .. } => command_line(command),
        TurnItemBody::FileChange { path, .. } => file("Writing", path),
        TurnItemBody::Tool { name, input, .. } => match name.as_str() {
            "read" | "view" => {
                let path = ["path", "filePath", "file_path"]
                    .iter()
                    .find_map(|key| input.get(*key)?.as_str())
                    .unwrap_or_default();
                file("Reading", path)
            }
            "grep" | "search" => "Searching".into(),
            "glob" | "list" | "ls" => "Listing".into(),
            "webfetch" | "fetch" => "Fetching".into(),
            "websearch" | "codesearch" => "Searching the web".into(),
            "execute" => "Running code".into(),
            "skill" => "Loading skill".into(),
            "question" => "Asking".into(),
            _ => "Calling a tool".into(),
        },
        _ => return None,
    })
}

#[derive(Default)]
struct Progress {
    // An earlier run can resume when the newest run ends.
    runs: Vec<(RunId, BTreeMap<u64, String>)>,
    waiting: bool,
    shown: Option<String>,
    next: Option<Instant>,
}

impl Progress {
    fn current(&self) -> &str {
        self.runs
            .last()
            .and_then(|(_, items)| items.last_key_value())
            .map_or("Thinking", |(_, label)| label)
    }
}

#[derive(Default)]
pub(super) struct Activity {
    threads: HashMap<ThreadId, Progress>,
    pending: BTreeSet<ThreadId>,
    changed: Arc<Notify>,
}

impl Activity {
    pub(super) fn observe(&mut self, event: &Event) {
        let thread = match event {
            Event::RunStarted { run } => {
                let progress = self.threads.entry(run.thread.clone()).or_default();
                progress.runs.push((run.id.clone(), BTreeMap::new()));
                progress.waiting = false;
                // Skip very short runs and respect the interval across back-to-back runs.
                progress.next = Some(Instant::now() + INTERVAL);
                progress.shown = None;
                &run.thread
            }
            Event::RunFinished { thread, run, .. } => {
                let Some(progress) = self.threads.get_mut(thread) else {
                    return;
                };
                progress.runs.retain(|(id, _)| id != run);
                progress.shown = None;
                if progress.runs.is_empty() {
                    self.threads.remove(thread);
                    self.pending.remove(thread);
                    return;
                }
                thread
            }
            Event::ThreadDeleted { thread } => {
                self.threads.remove(thread);
                self.pending.remove(thread);
                return;
            }
            Event::ThreadStatusChanged {
                thread,
                status,
                activity,
            } => {
                let Some(progress) = self.threads.get_mut(thread) else {
                    return;
                };
                progress.waiting = *status != ThreadStatus::Running;
                progress.shown.clone_from(activity);
                if activity.is_some() {
                    progress.next = Some(Instant::now() + INTERVAL);
                    return;
                }
                thread
            }
            Event::ItemUpserted { item } => {
                let Some(progress) = self.threads.get_mut(&item.thread) else {
                    return;
                };
                let Some((_, items)) = progress
                    .runs
                    .iter_mut()
                    .find(|(id, _)| Some(id) == item.run.as_ref())
                else {
                    return;
                };
                if item.parent.is_none() && item.status == ItemStatus::Running {
                    let Some(label) = line(&item.body) else { return };
                    items.insert(item.ordinal, label);
                } else if items.remove(&item.ordinal).is_none() {
                    return;
                }
                &item.thread
            }
            _ => return,
        };
        if self.pending.insert(thread.clone()) {
            self.changed.notify_one();
        }
    }

    // Recompute the line under the commit lock, even for a delayed update. An approval or
    // run end can cancel it, and a burst of tool calls only sends the last one still open.
    fn due(&mut self, now: Instant) -> (Vec<Event>, Option<Instant>) {
        let mut events = Vec::new();
        let mut wake = None;
        self.pending.retain(|thread| {
            let progress = &self.threads[thread];
            let line = progress.current();
            if progress.waiting || progress.shown.as_deref() == Some(line) {
                return false;
            }
            if let Some(next) = progress.next.filter(|next| *next > now) {
                wake = Some(wake.map_or(next, |at: Instant| at.min(next)));
                return true;
            }
            events.push(Event::ThreadStatusChanged {
                thread: thread.clone(),
                status: ThreadStatus::Running,
                activity: Some(line.into()),
            });
            false
        });
        (events, wake)
    }
}

impl Inner {
    fn publish_activity(&mut self, live: &Live) -> Option<Instant> {
        let (events, next) = self.activity.due(Instant::now());
        if !events.is_empty()
            && let Err(error) = self.commit(
                live,
                Batch {
                    events,
                    ..Batch::default()
                },
            )
        {
            tracing::warn!(%error, "could not record thread activity");
        }
        next
    }
}

impl<B: Backend> Orchestrator<B> {
    pub(super) async fn follow_activity(&self) {
        let changed = self.with(|inner, _| inner.activity.changed.clone()).await;
        loop {
            match self.with(Inner::publish_activity).await {
                Some(at) => tokio::select! {
                    () = tokio::time::sleep_until(at) => {}
                    () = changed.notified() => {}
                },
                None => changed.notified().await,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::threads;
    use ftll_protocol::{RunOutcome, TurnItem};

    #[test]
    fn labels_keep_only_file_names_and_known_commands() {
        assert_eq!(command_line("cargo test --token private"), "Running cargo test");
        assert_eq!(command_line("git private"), "Running git");
        assert_eq!(command_line("TOKEN=private cargo test"), "Running");
        assert_eq!(command_line("arbitrary-private-command"), "Running");
        assert_eq!(file("Reading", r"C:\private\panel.rs"), "Reading panel.rs");
        assert_eq!(file("Reading", "https://example.test/private"), "Reading");
        assert_eq!(file("Reading", "path/file\nprivate"), "Reading");
        assert_eq!(file("Writing", &"é".repeat(80)).chars().count(), 60);
        let tool = |name: &str| TurnItemBody::Tool {
            name: name.into(),
            input: serde_json::json!({"query": "private", "filePath": "/private/panel.rs"}),
            output: Some("private".into()),
            images: vec![],
            metadata: serde_json::Value::Null,
        };
        assert_eq!(line(&tool("read")).as_deref(), Some("Reading panel.rs"));
        assert_eq!(line(&tool("grep")).as_deref(), Some("Searching"));
        assert_eq!(line(&tool("private")).as_deref(), Some("Calling a tool"));
    }

    #[tokio::test(start_paused = true)]
    async fn coalescing_respects_open_tools_waits_and_run_ends() {
        let mut activity = Activity::default();
        let thread = ThreadId::from("t");
        let run = threads::new_run(thread.clone(), 0);
        let item = |ordinal, status, path: &str| Event::ItemUpserted {
            item: TurnItem {
                id: ftll_protocol::TurnItemId(format!("i{ordinal}")),
                thread: thread.clone(),
                run: Some(run.id.clone()),
                ordinal,
                status,
                body: TurnItemBody::FileChange {
                    path: path.into(),
                    diffs: vec![],
                },
                parent: None,
                started_at: None,
                ended_at: None,
            },
        };
        let status = |status, label: Option<&str>| Event::ThreadStatusChanged {
            thread: thread.clone(),
            status,
            activity: label.map(str::to_owned),
        };
        activity.observe(&Event::RunStarted { run: run.clone() });
        activity.observe(&item(1, ItemStatus::Running, "one.rs"));
        let now = Instant::now() + INTERVAL;
        assert_eq!(activity.due(Instant::now()), (vec![], Some(now)));
        tokio::time::advance(INTERVAL).await;
        let first = status(ThreadStatus::Running, Some("Writing one.rs"));
        assert_eq!(activity.due(now), (vec![first.clone()], None));
        activity.observe(&first);
        activity.observe(&item(2, ItemStatus::Running, "two.rs"));
        activity.observe(&item(3, ItemStatus::Running, "three.rs"));
        activity.observe(&item(3, ItemStatus::Completed, "three.rs"));
        assert_eq!(
            activity.due(now + Duration::from_millis(999)),
            (vec![], Some(now + INTERVAL))
        );
        tokio::time::advance(INTERVAL).await;
        let second = status(ThreadStatus::Running, Some("Writing two.rs"));
        assert_eq!(activity.due(Instant::now()), (vec![second.clone()], None));
        activity.observe(&second);
        activity.observe(&item(2, ItemStatus::Completed, "two.rs"));
        activity.observe(&status(ThreadStatus::NeedsApproval, None));
        tokio::time::advance(INTERVAL).await;
        assert_eq!(activity.due(Instant::now()), (vec![], None));
        activity.observe(&status(ThreadStatus::Running, None));
        assert_eq!(activity.due(Instant::now()), (vec![first], None));
        activity.observe(&item(1, ItemStatus::Completed, "one.rs"));
        activity.observe(&Event::RunFinished {
            thread: thread.clone(),
            run: run.id.clone(),
            outcome: RunOutcome::Completed,
        });
        activity.observe(&item(4, ItemStatus::Running, "late.rs"));
        assert_eq!(activity.due(Instant::now()), (vec![], None));
        assert!(activity.threads.is_empty());
    }
}
