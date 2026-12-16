//! A repository's scripts: its config (`ftll.json`, else T3 Code's `t3.json`), run in the
//! thread's terminals, with the ports their processes listen on.
//!
//! - A script runs in a terminal of its own, `script-<id>`, typed into the user's login shell in
//!   the thread's folder, so it keeps running with no app attached and an app attaches to it by
//!   that id. Running one already running answers its run; running one that ended starts it
//!   again. Runs of one thread start and stop one at a time.
//! - While a script runs, a task looks for the ports its processes listen on ([`ports`]), soon
//!   after it starts and then every 2 s, and stops when the terminal ends.
//! - Stop closes its terminal, which ends every process it started (`terminal::pty::stop`).
//! - A repository's scripts are its own code: they run only once the user trusted the project.
//!   Making a worktree for a project whose config sets one up waits for that choice
//!   (`ErrorCode::Untrusted`, the same card an OpenCode config gets); a project run without its
//!   config makes worktrees without them.
//! - Setup scripts (`runOnWorktreeCreate`) start once a new thread's worktree is made. Settle
//!   scripts (`runOnSettle`) run in a thread's worktree each time a turn of it ends, one at a time
//!   on this machine; the terminal closes when one succeeds and stays when it fails.
//!   `stopOnSettle` scripts stop then.
//!
//! Script runs live with their terminals, in memory: a satellite that restarts has none.

pub mod ports;

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use ftll_backend::Backend;
use ftll_protocol::git::WorkspaceChoice;
use ftll_protocol::repo::{
    self, CONFIG_FILES, MAX_CONFIG_BYTES, RepoConfig, Script, ScriptRun, Scripts as Listed, Why,
};
use ftll_protocol::terminal::{Open, Size, Status};
use ftll_protocol::{ErrorCode, Event, EventRecord, Project, ProjectTrust, RpcError, Thread, ThreadId};
use tokio::sync::broadcast;

use crate::orchestrator::{Orchestrator, internal, not_found};
use crate::terminal::Term;

/// The size a script's terminal starts at, until an app attaches with its own.
const SIZE: Size = Size::new(120, 32);
/// The first look for ports after a script starts; the wait doubles up to [`POLL`].
const FIRST_POLL: Duration = Duration::from_millis(250);
/// How often a running script's ports are looked for.
const POLL: Duration = Duration::from_secs(2);
/// The longest a settle script holds the machine's turn.
const SETTLE_LIMIT: Duration = Duration::from_secs(600);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Entry {
    run: ScriptRun,
    term: Weak<Term>,
    ports: Arc<Mutex<Vec<u16>>>,
}

/// The scripts this satellite runs.
pub struct Scripts {
    runs: Mutex<HashMap<(ThreadId, String), Entry>>,
    threads: Mutex<HashMap<ThreadId, Arc<tokio::sync::Mutex<()>>>>,
    /// One settle script at a time on this machine.
    settle: Arc<tokio::sync::Semaphore>,
}

impl Default for Scripts {
    fn default() -> Self {
        Self {
            runs: Mutex::default(),
            threads: Mutex::default(),
            settle: Arc::new(tokio::sync::Semaphore::new(1)),
        }
    }
}

impl Scripts {
    fn thread_lock(&self, thread: &ThreadId) -> Arc<tokio::sync::Mutex<()>> {
        let mut threads = lock(&self.threads);
        threads.retain(|_, l| Arc::strong_count(l) > 1);
        threads.entry(thread.clone()).or_default().clone()
    }
}

/// What the user is asked before a repository's scripts run.
fn untrusted(config: &RepoConfig, scripts: &[&Script]) -> RpcError {
    let named = scripts
        .iter()
        .take(3)
        .map(|s| format!("{} ({})", s.name, s.command))
        .collect::<Vec<_>>()
        .join(", ");
    RpcError::new(
        ErrorCode::Untrusted,
        format!(
            "This repository's {} runs scripts on this machine: {named}. They run once you trust this folder.",
            config.file
        ),
    )
}

fn without_config() -> RpcError {
    RpcError::new(
        ErrorCode::Conflict,
        "You chose to run this project without its own config, so FTLL won't run its scripts.",
    )
}

/// Reads the repo config in `dir`: `ftll.json`, else `t3.json`. `Ok(None)` when there is
/// neither. Only a plain file is read, and only the file that was checked.
pub fn read_config_blocking(dir: &Path) -> Result<Option<RepoConfig>, String> {
    use std::os::unix::fs::MetadataExt;
    for name in CONFIG_FILES {
        let path = dir.join(name);
        let checked = match path.symlink_metadata() {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("couldn't read {name}: {error}")),
        };
        if !checked.is_file() {
            return Err(format!("{name} isn't a plain file, so FTLL doesn't read it"));
        }
        if checked.len() > MAX_CONFIG_BYTES {
            return Err(format!("{name} is over {} KB", MAX_CONFIG_BYTES / 1024));
        }
        let mut file = std::fs::File::open(&path).map_err(|e| format!("couldn't read {name}: {e}"))?;
        let opened = file
            .metadata()
            .map_err(|e| format!("couldn't read {name}: {e}"))?;
        // Swapped for something else between the check and the open.
        if (opened.dev(), opened.ino()) != (checked.dev(), checked.ino()) {
            return Err(format!("{name} changed while FTLL read it; try again"));
        }
        let mut text = String::new();
        file.by_ref()
            .take(MAX_CONFIG_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(|e| format!("couldn't read {name}: {e}"))?;
        return repo::parse_config(name, &text).map(Some);
    }
    Ok(None)
}

async fn read_config(dir: PathBuf) -> Result<Option<RepoConfig>, String> {
    tokio::task::spawn_blocking(move || read_config_blocking(&dir))
        .await
        .map_err(|e| e.to_string())?
}

/// Looks for `term`'s ports until it ends.
async fn poll_ports(term: Weak<Term>, ports: Arc<Mutex<Vec<u16>>>) {
    let Some((pid, mut state)) = term.upgrade().map(|t| (t.pid(), t.state.subscribe())) else {
        return;
    };
    let Some(pid) = pid else { return };
    let mut wait = FIRST_POLL;
    loop {
        {
            let now = state.borrow();
            if now.closed || now.status != Status::Running {
                break;
            }
        }
        match ports::listening(pid).await {
            Ok(found) => *lock(&ports) = found,
            Err(error) => tracing::debug!(%error, "couldn't look for a script's ports"),
        }
        let ended = state.wait_for(|s| s.closed || s.status != Status::Running);
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            _ = ended => break,
        }
        wait = (wait * 2).min(POLL);
    }
    lock(&ports).clear();
}

impl<B: Backend> Orchestrator<B> {
    async fn script_thread(&self, thread: &ThreadId) -> Result<(Thread, Project), RpcError> {
        let id = thread.clone();
        self.read(move |store| -> crate::store::Result<_> {
            let Some(thread) = store.thread(&id)? else {
                return Ok(None);
            };
            Ok(store.project(&thread.project)?.map(|p| (thread, p)))
        })
        .await
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("thread {thread}")))
    }

    /// The thread's repo config, its trust, and the runs it has.
    pub(crate) async fn scripts_list(&self, thread: ThreadId) -> Result<Listed, RpcError> {
        let (record, project) = self.script_thread(&thread).await?;
        if record
            .workspace
            .as_ref()
            .is_some_and(|w| !w.repositories.is_empty())
        {
            return Ok(Listed {
                config: None,
                error: None,
                trusted: false,
                runs: Vec::new(),
            });
        }
        let dir = self.terminal_dir(&thread).await?;
        let (config, error) = match read_config(dir).await {
            Ok(config) => (config, None),
            Err(error) => (None, Some(error)),
        };
        Ok(Listed {
            config,
            error,
            trusted: project.trust == ProjectTrust::Trusted,
            runs: self.script_runs(&thread),
        })
    }

    /// The thread's runs whose terminal is still the one they started, as they stand now.
    fn script_runs(&self, thread: &ThreadId) -> Vec<ScriptRun> {
        let mut runs = lock(&self.scripts.runs);
        let terminals = &self.terminals;
        runs.retain(|(t, _), entry| {
            t != thread
                || terminals
                    .get(t, &entry.run.terminal)
                    .is_some_and(|term| entry.term.upgrade().is_some_and(|mine| Arc::ptr_eq(&mine, &term)))
        });
        let mut out: Vec<ScriptRun> = runs
            .iter()
            .filter(|((t, _), _)| t == thread)
            .filter_map(|(_, entry)| {
                let term = entry.term.upgrade()?;
                let mut run = entry.run.clone();
                run.status = term.info().status;
                run.ports = if run.status == Status::Running {
                    lock(&entry.ports).clone()
                } else {
                    Vec::new()
                };
                Some(run)
            })
            .collect();
        out.sort_by(|a, b| (a.started_at, &a.script).cmp(&(b.started_at, &b.script)));
        out
    }

    /// `scripts.run`: the user runs `script`.
    pub(crate) async fn scripts_run(&self, thread: ThreadId, script: String) -> Result<ScriptRun, RpcError> {
        let (record, project) = self.script_thread(&thread).await?;
        if record
            .workspace
            .as_ref()
            .is_some_and(|w| !w.repositories.is_empty())
        {
            return Err(not_found("Open one repository to run its scripts"));
        }
        let dir = self.terminal_dir(&thread).await?;
        let config = read_config(dir.clone())
            .await
            .map_err(|error| RpcError::new(ErrorCode::BadRequest, error))?
            .ok_or_else(|| not_found("This folder has no ftll.json or t3.json"))?;
        let found = config
            .script(&script)
            .cloned()
            .ok_or_else(|| not_found(format!("{} names no script “{script}”", config.file)))?;
        match project.trust {
            ProjectTrust::Trusted => {}
            ProjectTrust::Undecided => return Err(untrusted(&config, &[&found])),
            ProjectTrust::WithoutProjectConfig => return Err(without_config()),
        }
        self.start_script(&thread, &found, dir, Why::User).await
    }

    /// Starts `script` in its terminal in `dir`, or answers its run going.
    async fn start_script(
        &self,
        thread: &ThreadId,
        script: &Script,
        dir: PathBuf,
        why: Why,
    ) -> Result<ScriptRun, RpcError> {
        let turn = self.scripts.thread_lock(thread);
        let _turn = turn.lock().await;
        let terminal = script.terminal();
        if let Some(term) = self.terminals.get(thread, &terminal) {
            if term.info().status == Status::Running {
                if let Some(run) = self
                    .script_runs(thread)
                    .into_iter()
                    .find(|r| r.script == script.id)
                {
                    return Ok(run);
                }
                // A terminal by that id the user opened by hand: not this script's to take over.
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    format!("A terminal named {terminal} is already running"),
                ));
            }
            self.terminals.close(thread, &terminal);
        }
        let command = match why {
            // The terminal closes once it succeeds, and stays to show why when it fails.
            Why::Settled => format!("{} && exit", script.command),
            Why::User | Why::WorktreeCreated => script.command.clone(),
        };
        let open = Open {
            command: Some(command),
        };
        let term = self
            .terminals
            .get_or_open(thread, &terminal, Some(open), SIZE, async { Ok(dir) })
            .await?;
        let ports = Arc::new(Mutex::new(Vec::new()));
        let run = ScriptRun {
            script: script.id.clone(),
            name: script.name.clone(),
            terminal,
            status: Status::Running,
            ports: Vec::new(),
            preview_url: script.preview_url.clone(),
            why,
            started_at: crate::store::now(),
        };
        lock(&self.scripts.runs).insert(
            (thread.clone(), script.id.clone()),
            Entry {
                run: run.clone(),
                term: Arc::downgrade(&term),
                ports: ports.clone(),
            },
        );
        tokio::spawn(poll_ports(Arc::downgrade(&term), ports));
        tracing::info!(%thread, script = %script.id, ?why, "started a script");
        Ok(run)
    }

    /// `scripts.stop`: ends the script's terminal and everything it started.
    pub(crate) async fn scripts_stop(&self, thread: ThreadId, script: String) -> Result<(), RpcError> {
        self.script_thread(&thread).await?;
        let turn = self.scripts.thread_lock(&thread);
        let _turn = turn.lock().await;
        let entry = lock(&self.scripts.runs).remove(&(thread.clone(), script.clone()));
        let terminal = entry.map_or_else(|| repo::terminal_of(&script), |e| e.run.terminal);
        self.terminals.close(&thread, &terminal);
        Ok(())
    }

    /// Before a worktree is made for `project`: a config that sets worktrees up waits for the
    /// user to trust the project.
    pub(crate) async fn scripts_setup_check(
        &self,
        project: &Project,
        choice: &WorkspaceChoice,
    ) -> Result<(), RpcError> {
        if !makes_worktree(choice) || project.trust != ProjectTrust::Undecided {
            return Ok(());
        }
        // A config too broken to read sets nothing up; the user sees why in the scripts menu.
        let Ok(Some(config)) = read_config(PathBuf::from(&project.path)).await else {
            return Ok(());
        };
        let setup: Vec<&Script> = config
            .scripts
            .iter()
            .filter(|s| s.run_on_worktree_create)
            .collect();
        if setup.is_empty() {
            return Ok(());
        }
        Err(untrusted(&config, &setup))
    }

    /// Once a new thread's worktree is made and the thread recorded: its setup scripts start.
    pub(crate) fn scripts_after_create(&self, thread: &Thread, project: &Project, choice: &WorkspaceChoice) {
        if !makes_worktree(choice) || project.trust != ProjectTrust::Trusted || thread.workspace.is_none() {
            return;
        }
        let Some(me) = self.me.upgrade() else { return };
        let thread = thread.id.clone();
        tokio::spawn(async move {
            if let Err(error) = me.run_setup(&thread).await {
                tracing::warn!(%thread, %error, "a worktree's setup script didn't start");
            }
        });
    }

    async fn run_setup(&self, thread: &ThreadId) -> Result<(), RpcError> {
        let dir = self.terminal_dir(thread).await?;
        let Some(config) = read_config(dir.clone())
            .await
            .map_err(|e| RpcError::new(ErrorCode::BadRequest, e))?
        else {
            return Ok(());
        };
        for script in config.scripts.iter().filter(|s| s.run_on_worktree_create) {
            self.start_script(thread, script, dir.clone(), Why::WorktreeCreated)
                .await?;
        }
        Ok(())
    }

    /// Runs settle scripts as the log says turns end, until the log closes. Subscribes when
    /// called, so a turn that ends before the task first runs still counts.
    pub fn keep_scripts(self: Arc<Self>) -> impl std::future::Future<Output = ()> {
        let live = self.live();
        self.keep_scripts_from(live)
    }

    async fn keep_scripts_from(self: Arc<Self>, mut live: broadcast::Receiver<EventRecord>) {
        loop {
            let thread = match live.recv().await {
                Ok(EventRecord {
                    event: Event::RunFinished { thread, run, .. },
                    ..
                }) if !crate::git::autopilot::automated(&run) => thread,
                Ok(_) => continue,
                // Settling is upkeep: a turn missed while lagging settles with the next.
                Err(broadcast::error::RecvError::Lagged(missed)) => {
                    tracing::debug!(missed, "settle scripts fell behind the log");
                    continue;
                }
                Err(broadcast::error::RecvError::Closed) => return,
            };
            let this = self.clone();
            tokio::spawn(async move {
                if let Err(error) = this.settle(&thread).await {
                    tracing::debug!(%thread, %error, "no settle scripts");
                }
            });
        }
    }

    async fn settle(&self, thread: &ThreadId) -> Result<(), RpcError> {
        let (record, project) = self.script_thread(thread).await?;
        // The owner project's trust does not extend to the shared container.
        if record
            .workspace
            .as_ref()
            .is_some_and(|w| !w.repositories.is_empty())
        {
            return Ok(());
        }
        let dir = self.terminal_dir(thread).await?;
        let Some(config) = read_config(dir.clone())
            .await
            .map_err(|e| RpcError::new(ErrorCode::BadRequest, e))?
        else {
            return Ok(());
        };
        for script in config.scripts.iter().filter(|s| s.stop_on_settle) {
            self.scripts_stop(thread.clone(), script.id.clone()).await?;
        }
        if project.trust != ProjectTrust::Trusted || record.workspace.is_none() {
            return Ok(());
        }
        for script in config.scripts.iter().filter(|s| s.run_on_settle) {
            let turn = self
                .scripts
                .settle
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?;
            let run = self
                .start_script(thread, script, dir.clone(), Why::Settled)
                .await?;
            let Some(term) = self.terminals.get(thread, &run.terminal) else {
                continue;
            };
            let mut state = term.state.subscribe();
            drop(term);
            let ended = tokio::time::timeout(
                SETTLE_LIMIT,
                state.wait_for(|s| s.closed || s.status != Status::Running),
            )
            .await;
            let succeeded = matches!(&ended, Ok(Ok(s)) if s.status == Status::Exited { code: Some(0) });
            if succeeded {
                lock(&self.scripts.runs).remove(&(thread.clone(), script.id.clone()));
                self.terminals.close(thread, &run.terminal);
            }
            drop(turn);
        }
        Ok(())
    }
}

impl<B: Backend> Orchestrator<B> {
    /// Runs a repository command: scripts, clones, pull, init and restore.
    pub(crate) async fn repo(
        &self,
        request: ftll_protocol::RequestId,
        command: repo::Command,
    ) -> crate::store::Outcome {
        use ftll_protocol::Reply;
        use ftll_protocol::repo::{Command as C, Reply as R};
        let reply = match command {
            C::ScriptsList { thread } => R::Scripts {
                scripts: self.scripts_list(thread).await?,
            },
            C::ScriptsRun { thread, script } => R::ScriptRun {
                run: self.scripts_run(thread, script).await?,
            },
            C::ScriptsStop { thread, script } => {
                self.scripts_stop(thread, script).await?;
                return Ok(Reply::Accepted);
            }
            C::CloneStart { .. } | C::CloneRepos { .. } => {
                return Err(RpcError::bad_request(
                    "Ask the Construct to clone or list repositories",
                ));
            }
            C::CloneList { .. } => R::Clones {
                jobs: self.clone_list().await?,
            },
            C::CloneCancel { job, .. } => R::Clone {
                job: self.clone_cancel(job).await?,
            },
            C::GitPull { thread } => R::Pulled {
                pulled: self.git_pull(thread).await?,
            },
            C::GitInit { project, remote } => {
                self.git_init(project, remote).await?;
                return Ok(Reply::Accepted);
            }
            C::GitRestorePlan { thread, run } => R::RestorePlan {
                plan: self.restore_plan(thread, run).await?,
            },
            C::GitRestore {
                thread,
                run,
                expect,
                paths,
            } => R::Restored {
                restored: self.restore(&request, thread, run, expect, paths).await?,
            },
            C::GitRestoreUndo { thread, kept } => R::Restored {
                restored: self.restore_undo(&request, thread, kept).await?,
            },
            // New and publish (N1)
            C::ProjectCreate { name, parent, .. } => {
                let (project, note) = self.project_create(name, parent).await?;
                R::Created { project, note }
            }
            C::GitPublish {
                project,
                name,
                approved_hooks,
                ..
            } => {
                return self.git_publish(request, project, name, approved_hooks).await;
            }
            C::GitHookPreview { hooks, index } => R::GitHookPreview {
                text: self.hook_preview(hooks, index).await?,
            },
            C::GitPublishOwners { .. } => {
                return Err(ftll_protocol::RpcError::bad_request(
                    "Ask the Construct for GitHub accounts.",
                ));
            }
        };
        Ok(Reply::Repo(reply))
    }
}

fn makes_worktree(choice: &WorkspaceChoice) -> bool {
    matches!(
        choice,
        WorkspaceChoice::NewWorktree { .. } | WorkspaceChoice::PullRequest { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ftll_json_comes_before_t3_json_and_only_plain_files_are_read() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_config_blocking(dir.path()).unwrap(), None);
        std::fs::write(
            dir.path().join("t3.json"),
            r#"{"scripts":[{"name":"Dev","command":"pnpm dev"}]}"#,
        )
        .unwrap();
        assert_eq!(read_config_blocking(dir.path()).unwrap().unwrap().file, "t3.json");
        std::fs::write(
            dir.path().join("ftll.json"),
            r#"{"scripts":[{"name":"Serve","command":"python3 -m http.server 0"}]}"#,
        )
        .unwrap();
        let config = read_config_blocking(dir.path()).unwrap().unwrap();
        assert_eq!(
            (config.file.as_str(), config.scripts[0].id.as_str()),
            ("ftll.json", "serve")
        );

        std::fs::remove_file(dir.path().join("ftll.json")).unwrap();
        std::os::unix::fs::symlink("/etc/hosts", dir.path().join("ftll.json")).unwrap();
        let refused = read_config_blocking(dir.path()).unwrap_err();
        assert!(refused.contains("plain file"), "{refused}");
    }
}
