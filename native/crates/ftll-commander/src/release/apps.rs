//! App updates use the newest authenticated link of each paired desktop.
//! The link can ask the app to stage a release. Only its user can restart it.

use std::collections::HashMap;
use std::sync::Arc;

use ftll_link::Link;
use ftll_protocol::machine::DeviceId;
use ftll_protocol::update::{Participant, Progress, StageApp, Target};
use ftll_release::Version;

use super::fleet::{self, Rollout};
use super::{Commander, RETRY_MACHINE, current};

struct Desktop {
    generation: u64,
    link: Link,
    version: Version,
}

fn connected(commander: &Commander) -> HashMap<DeviceId, Desktop> {
    let mut apps = HashMap::<DeviceId, Desktop>::new();
    for (device, generation, link) in commander.trust().client_links() {
        let Some(version) = link
            .remote()
            .software
            .as_deref()
            .and_then(|s| s.strip_prefix("ftll-client "))
            .and_then(|s| Version::parse(s).ok())
        else {
            continue;
        };
        if apps.get(&device).is_none_or(|old| old.generation < generation) {
            apps.insert(
                device,
                Desktop {
                    generation,
                    link,
                    version,
                },
            );
        }
    }
    apps
}

pub(super) fn participants(commander: &Commander) -> Vec<Participant> {
    let mut apps: Vec<_> = connected(commander)
        .into_iter()
        .map(|(device, app)| Participant {
            target: Target::Client { device },
            name: app.link.remote().name.clone(),
            current: Some(app.version.to_string()),
            attempt: 1,
            progress: if app.version == current() {
                Progress::Current
            } else {
                Progress::Queued
            },
        })
        .collect();
    apps.sort_by(|a, b| a.name.cmp(&b.name));
    apps
}

pub(super) struct Offer {
    device: DeviceId,
    app: Desktop,
    request: StageApp,
}

impl Rollout {
    pub(super) fn clients(&mut self, commander: &Commander, published: bool) -> Vec<Offer> {
        if self.version != current() {
            return Vec::new();
        }
        // A disconnected or failed satellite doesn't block the other Macs.
        let waiting = self.rows.iter().any(|r| {
            matches!(r.participant.target, Target::Satellite { .. })
                && !matches!(
                    r.participant.progress,
                    Progress::Current | Progress::Failed { .. } | Progress::Offline
                )
        });
        let mut apps = connected(commander);
        let mut offers = Vec::new();
        let state = commander.releases().state();
        for row in &mut self.rows {
            let Target::Client { device } = row.participant.target.clone() else {
                continue;
            };
            let Some(app) = apps.remove(&device) else {
                if !row.failed() && !matches!(row.participant.progress, Progress::Current) {
                    row.change(Progress::Offline);
                }
                continue;
            };
            row.participant.current = Some(app.version.to_string());
            if app.version == self.version {
                row.change(Progress::Current);
            } else if row.failed() {
                continue;
            } else if !self.version.cmp_precedence(&app.version).is_gt() {
                row.fail("This app is newer than the Construct.");
            } else if waiting {
                row.change(Progress::Queued);
            } else if !published {
                row.fail("The Construct's release isn't published.");
            } else if state.staging.get(&device) != Some(&app.generation) {
                if !matches!(
                    row.participant.progress,
                    Progress::AwaitingConsent | Progress::Restarting
                ) {
                    row.change(Progress::Downloading { percent: None });
                }
                offers.push(Offer {
                    device,
                    app,
                    request: StageApp {
                        version: self.version.to_string(),
                        attempt: row.participant.attempt,
                    },
                });
            }
        }
        offers
    }
}

impl Offer {
    pub(super) fn send(self, commander: &Arc<Commander>) {
        let Self { device, app, request } = self;
        commander
            .releases()
            .state()
            .staging
            .insert(device.clone(), app.generation);
        let weak = Arc::downgrade(commander);
        tokio::spawn(async move {
            let result = app
                .link
                .request_within::<_, Progress>(&request, RETRY_MACHINE)
                .await;
            let Some(commander) = weak.upgrade() else { return };
            let live = commander.releases();
            let _one = live.checking.lock().await;
            let mut rollout = {
                let mut state = live.state();
                if state.staging.get(&device) != Some(&app.generation) {
                    return;
                }
                state.staging.remove(&device);
                let Some(rollout) = state.rollout.clone() else {
                    return;
                };
                rollout
            };
            if rollout.version.to_string() != request.version
                || connected(&commander)
                    .get(&device)
                    .is_none_or(|now| now.generation != app.generation)
            {
                return;
            }
            let Ok(row) = rollout.find(&Target::Client { device }) else {
                return;
            };
            if row.participant.attempt != request.attempt {
                return;
            }
            let before = row.participant.progress.clone();
            match result {
                Ok(progress @ (Progress::AwaitingConsent | Progress::Restarting)) => row.change(progress),
                Ok(Progress::Failed { reason }) => row.fail(&reason),
                // Only a new handshake on the expected version can prove the swap.
                Ok(_) => row.fail("The app returned an unexpected update status."),
                Err(error) => row.fail(&error.to_string()),
            }
            if row.participant.progress != before
                && let Err(error) = fleet::save(&commander, &rollout).await
            {
                tracing::error!(%error, "saving the app's update progress");
            }
        });
    }
}
