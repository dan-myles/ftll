//! One explicit rollout. Checkpoint the intent before handing off to another process.
//! All writers hold Live::checking. An old reply can only finish its own attempt.

use std::sync::Arc;

use ftll_protocol::update::{Command, Fleet, Participant, Progress, Target, Transition};
use ftll_protocol::{ErrorCode, Reply, RpcError};
use ftll_release::Version;
use serde::{Deserialize, Serialize};

use super::{Commander, Phase, current, wire};

const HISTORY: usize = 32;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Rollout {
    #[serde(serialize_with = "encode", deserialize_with = "decode")]
    pub(super) version: Version,
    pub(super) rows: Vec<Row>,
}

fn encode<S: serde::Serializer>(version: &Version, s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(version)
}

fn decode<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Version, D::Error> {
    Version::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Row {
    pub(super) participant: Participant,
    history: Vec<Transition>,
}

impl Row {
    fn new(target: Target, name: String, current: Option<String>, version: &Version) -> Self {
        let progress = if current.as_deref() == Some(&version.to_string()) {
            Progress::Current
        } else {
            Progress::Queued
        };
        let mut row = Row {
            participant: Participant {
                target,
                name,
                current,
                attempt: 1,
                progress,
            },
            history: Vec::new(),
        };
        row.record();
        row
    }

    fn record(&mut self) {
        if self.history.len() == HISTORY {
            self.history.remove(0);
        }
        self.history.push(Transition {
            at: ftll_store::now(),
            attempt: self.participant.attempt,
            progress: self.participant.progress.clone(),
        });
    }

    pub(super) fn change(&mut self, progress: Progress) {
        if self.participant.progress != progress {
            self.participant.progress = progress;
            self.record();
        }
    }

    pub(super) fn fail(&mut self, error: &str) {
        self.change(Progress::Failed {
            reason: error.chars().take(1024).collect(),
        });
    }

    pub(super) fn failed(&self) -> bool {
        matches!(self.participant.progress, Progress::Failed { .. })
    }
}

pub(super) enum Action {
    FollowChannel,
    Wait,
    Send(u32),
}

impl Rollout {
    pub(super) fn status(&self) -> Fleet {
        Fleet {
            version: self.version.to_string(),
            participants: self.rows.iter().map(|row| row.participant.clone()).collect(),
        }
    }

    pub(super) fn find(&mut self, target: &Target) -> Result<&mut Row, RpcError> {
        self.rows
            .iter_mut()
            .find(|row| row.participant.target == *target)
            .ok_or_else(|| RpcError::bad_request("This machine isn't in the update."))
    }

    fn construct(&mut self) -> &mut Row {
        &mut self.rows[0]
    }

    pub(super) fn pending(&self) -> Option<&Version> {
        (self.version > current() && !self.rows[0].failed()).then_some(&self.version)
    }

    /// An unlisted machine continues to follow the Construct on its normal schedule.
    pub(super) fn observe(
        &mut self,
        machine: &ftll_protocol::machine::Machine,
        previous: Option<&super::Follow>,
        busy: super::Busy,
        published: bool,
    ) -> Action {
        if self.version != current() {
            return Action::FollowChannel;
        }
        let version = self.version.clone();
        let Ok(row) = self.find(&Target::Satellite {
            machine: machine.id.clone(),
        }) else {
            return Action::FollowChannel;
        };
        let theirs = ftll_release::version_of(&machine.software);
        row.participant.current = theirs.as_ref().map(ToString::to_string);
        if theirs.as_ref() == Some(&version) {
            row.change(Progress::Current);
        } else if row.failed() {
            return Action::Wait;
        } else if let Some(reason) = previous.and_then(|f| f.error.as_deref()) {
            row.fail(reason);
        } else if matches!(row.participant.progress, Progress::Restarting) {
            let elapsed = ftll_store::now().saturating_sub(row.history.last().map_or(0, |e| e.at));
            if elapsed > wire::ROLLBACK_SECS as i64 * 1000 {
                row.fail("The machine didn't return on the new release within 60 seconds.");
            }
        } else if previous.is_some_and(|f| f.accepted) {
            row.change(Progress::Restarting);
        } else if machine.status != ftll_protocol::machine::MachineStatus::Online {
            row.change(Progress::Offline);
        } else if theirs.is_none() {
            row.fail("This machine didn't report an FTLL version.");
        } else if theirs.as_ref().is_some_and(|v| v > &version) {
            row.fail("This machine runs a newer version of FTLL.");
        } else if !published {
            row.fail("The Construct's release isn't published.");
        } else if busy.any() {
            row.change(Progress::Waiting {
                threads: busy.threads,
                builds: busy.builds,
            });
        } else {
            row.change(Progress::Downloading { percent: None });
            if previous.is_none() {
                return Action::Send(row.participant.attempt);
            }
        }
        Action::Wait
    }

    pub(super) fn failed_on(&self, version: &Version, target: &Target) -> bool {
        self.version == *version
            && self
                .rows
                .iter()
                .any(|row| row.participant.target == *target && row.failed())
    }

    /// A restart can leave a hand-off without an answer. Only the version now running
    /// proves success. Never repeat a swap when the old binary came back.
    pub(super) fn recover(&mut self) {
        let version = self.version.clone();
        let row = self.construct();
        row.participant.current = Some(current().to_string());
        if current() == version {
            row.change(Progress::Current);
        } else if matches!(row.participant.progress, Progress::Restarting) {
            row.fail("The Construct restarted on its previous version.");
        }
    }

    pub(super) fn phase(&mut self, phase: &Phase) {
        let row = self.construct();
        match phase {
            Phase::Downloading { .. } => row.change(Progress::Downloading { percent: None }),
            Phase::Waiting { running, builds, .. } => row.change(Progress::Waiting {
                threads: *running,
                builds: *builds,
            }),
            Phase::Applying { .. } => row.change(Progress::Restarting),
            Phase::Failed { error } => row.fail(error),
            _ => {}
        }
    }
}

/// Keep a single journal beside the verified downloads. Unlike the event log it
/// must never travel with a backup restored onto another installation.
pub(super) async fn load(commander: &Commander) -> Result<Option<Rollout>, RpcError> {
    let path = super::folder(commander).await.join("fleet.json");
    match tokio::fs::read(path).await {
        Ok(bytes) => {
            let mut rollout: Rollout = serde_json::from_slice(&bytes).map_err(RpcError::internal)?;
            if !matches!(
                rollout.rows.first().map(|r| &r.participant.target),
                Some(Target::Construct)
            ) {
                return Err(RpcError::internal("missing Construct in update journal"));
            }
            rollout.recover();
            Ok(Some(rollout))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(RpcError::internal(e)),
    }
}

pub(super) async fn save(commander: &Commander, rollout: &Rollout) -> Result<(), RpcError> {
    let dir = super::folder(commander).await;
    let snapshot = rollout.clone();
    tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&dir).map_err(RpcError::internal)?;
        let mut staged = tempfile::NamedTempFile::new_in(&dir).map_err(RpcError::internal)?;
        serde_json::to_writer(&mut staged, &snapshot).map_err(RpcError::internal)?;
        staged.as_file().sync_all().map_err(RpcError::internal)?;
        staged
            .persist(dir.join("fleet.json"))
            .map_err(RpcError::internal)?;
        Ok::<_, RpcError>(())
    })
    .await
    .map_err(RpcError::internal)??;
    commander.releases().state().rollout = Some(rollout.clone());
    Ok(())
}

async fn begin(commander: &Arc<Commander>, version: &str) -> Result<(), RpcError> {
    let live = commander.releases();
    let selected = Version::parse(version).map_err(|_| RpcError::bad_request("Invalid release version."))?;
    let status = super::status(commander).await;
    if let Some(rollout) = &status.fleet {
        if rollout.version == version {
            return Ok(());
        }
        if live
            .state()
            .rollout
            .as_ref()
            .is_some_and(|r| r.pending().is_some())
            || rollout
                .participants
                .iter()
                .any(|p| matches!(p.progress, Progress::Downloading { .. } | Progress::Restarting))
        {
            return Err(RpcError::bad_request("An update is still in progress."));
        }
    }
    if selected != current() {
        if !selected.cmp_precedence(&current()).is_gt()
            || !status.available.is_some_and(|a| a.version == version)
        {
            return Err(RpcError::bad_request(
                "The available release changed. Check for updates again.",
            ));
        }
        if let Some(reason) = status.unsupported {
            return Err(RpcError::new(ErrorCode::Unsupported, reason));
        }
    }
    if matches!(status.phase, Phase::Applying { .. }) {
        return Err(RpcError::bad_request("The Construct is already restarting."));
    }
    let mut rows = vec![Row::new(
        Target::Construct,
        commander.name().into(),
        Some(status.current),
        &selected,
    )];
    for machine in status.machines {
        if commander.home() != Some(&machine.machine) {
            rows.push(Row::new(
                Target::Satellite {
                    machine: machine.machine,
                },
                machine.name,
                machine.version,
                &selected,
            ));
        }
    }
    for app in status.clients {
        rows.push(Row::new(app.target, app.name, app.current, &selected));
    }
    save(
        commander,
        &Rollout {
            version: selected,
            rows,
        },
    )
    .await?;
    live.wake.notify_one();
    Ok(())
}

pub(crate) async fn command(commander: &Arc<Commander>, command: Command) -> Result<Reply, RpcError> {
    let live = commander.releases();
    let retry = match &command {
        Command::Retry { attempt, .. } => Some(*attempt),
        _ => None,
    };
    let _one = live.checking.lock().await;
    match command {
        Command::Fleet { version } => begin(commander, &version).await?,
        Command::Logs { version, target } | Command::Retry { version, target, .. } => {
            let mut rollout = live
                .state()
                .rollout
                .clone()
                .filter(|r| r.version.to_string() == version)
                .ok_or_else(|| RpcError::bad_request("This update is no longer active."))?;
            let row = rollout.find(&target)?;
            let Some(attempt) = retry else {
                return Ok(Reply::Release(wire::Reply::Logs {
                    entries: row.history.clone(),
                }));
            };
            if attempt == row.participant.attempt && row.failed() {
                row.participant.attempt += 1;
                row.change(Progress::Queued);
                save(commander, &rollout).await?;
                match target {
                    Target::Satellite { machine } => {
                        live.state().machines.remove(&machine);
                    }
                    Target::Construct => {
                        live.state().failed = None;
                    }
                    Target::Client { device } => {
                        live.state().staging.remove(&device);
                    }
                }
                live.wake.notify_one();
            } else if attempt >= row.participant.attempt {
                return Err(RpcError::bad_request("Only a failed update can be retried."));
            }
        }
        _ => return Err(RpcError::bad_request("Not a fleet update.")),
    }
    Ok(Reply::Release(wire::Reply::Status {
        status: Box::new(super::status(commander).await),
    }))
}

/// Called under the check lock, before handing off the install and after a failure.
pub(super) async fn checkpoint(commander: &Commander) -> bool {
    let mut rollout = {
        let state = commander.releases().state();
        let Some(saved) = &state.rollout else {
            return true;
        };
        if saved.pending().is_none() {
            return true;
        }
        let mut rollout = saved.clone();
        rollout.phase(&state.phase);
        if saved.rows[0].participant == rollout.rows[0].participant {
            return true;
        }
        rollout
    };
    if let Err(error) = save(commander, &rollout).await {
        tracing::error!(%error, "saving the fleet update journal");
        rollout.construct().fail(&error.message);
        commander.releases().state().rollout = Some(rollout);
        return false;
    }
    true
}
