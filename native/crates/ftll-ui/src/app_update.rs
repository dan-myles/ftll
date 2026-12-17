//! Self-update (U6): the app takes its commander's build. When the commander runs another build
//! than the `ftll` in the app's bundle, the menu and the palette offer "Restart to update": the
//! app asks for the commander's bundle (`update.app`), fetches it off the UI thread, and hands it to
//! its device (`ftll_client::app_update`), which swaps the bundle and opens the new app; this one
//! then quits. The UI never touches the bundle itself.

use crate::i18n::Translate;
use std::sync::{Arc, Mutex, PoisonError};

use crate::theme::{self, Theme, parts::Tone, space, text};
use ftll_client::{DeviceEvent, Update};
use ftll_protocol::{Command, Reply, RequestId};
use rune::{El, Tx, col, row};

use crate::app::State;

#[derive(Debug, Default)]
pub struct AppUpdate {
    /// The build of the `ftll` in this app's bundle, as the device found it.
    pub bundled: Option<String>,
    /// `update.app` on its way.
    asking: Option<RequestId>,
    /// Fetching and installing; nothing more is asked meanwhile.
    pub installing: bool,
    /// A failed download stays visible through automatic reconnect attempts.
    release_error: Option<String>,
    deferred: Option<String>,
    /// Why the update stopped, from the fetch's thread.
    failed: Arc<Mutex<Option<String>>>,
    /// The new app is opening: this one quits at the next poll.
    quit: bool,
}

impl AppUpdate {
    /// Motion (A1): whether `request` is the app's update asked of the commander.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        self.asking.as_ref() == Some(request)
    }
}

/// Whether the commander runs another build than this app's: "Restart to update" holds.
pub fn updatable(s: &State) -> bool {
    if s.store.app_upgrade.is_some() {
        return s.app_update.bundled.is_some() && !s.app_update.installing;
    }
    let ours = s.app_update.bundled.as_deref();
    let commander = crate::machines::fleet(s)
        .and_then(|f| f.software.as_deref())
        .and_then(ftll_protocol::update::build_of);
    match (ours, commander) {
        (Some(ours), Some(theirs)) => ours != theirs && !s.app_update.installing,
        _ => false,
    }
}

impl State {
    /// A refused client can fetch the exact release even without a live link.
    pub fn update_app(&mut self) {
        if !updatable(self) || self.app_update.asking.is_some() {
            return;
        }
        if let Some(version) = &self.store.app_upgrade {
            self.app_update.deferred = None;
            self.app_update.release_error = None;
            let result = self
                .device
                .as_ref()
                .ok_or_else(|| self.tr("This app can't update itself.").to_owned())
                .and_then(|device| device.install_release(version.clone()));
            match result {
                Ok(()) => self.app_update.installing = true,
                Err(error) => self.app_update.release_error = Some(error),
            }
            return;
        }
        self.app_update.asking = self.send(Command::Update(ftll_protocol::update::Command::App));
        if self.app_update.asking.is_some() {
            self.app_update.installing = true;
        }
    }

    /// The commander's bundle: fetched off the UI thread and handed to the device.
    pub(crate) fn app_update_reply(&mut self, update: &Update) {
        let language = self.keys.remembered.language;
        match update {
            Update::AppUpgrade(version) => {
                if version != &self.store.app_upgrade {
                    self.app_update.release_error = None;
                }
                // A request on the old link cannot supply a bundle after a refusal.
                if self.app_update.asking.take().is_some() {
                    self.app_update.installing = false;
                }
            }
            Update::Connected { .. } => self.app_update.release_error = None,
            _ => {}
        }
        let Some(asking) = self.app_update.asking.clone() else {
            return;
        };
        match update {
            Update::Replied {
                request,
                reply: Reply::AppBundle { blob, build, .. },
            } if *request == asking => {
                self.app_update.asking = None;
                let receiver = self.outbox.as_ref().and_then(|o| o.get_blob(blob.clone()));
                let (Some(receiver), Some(device)) = (receiver, self.device.clone()) else {
                    self.app_update.installing = false;
                    self.notice = Some(language.tr("This app can't update itself.").into());
                    return;
                };
                let (failed, build) = (self.app_update.failed.clone(), build.clone());
                let _ = std::thread::Builder::new()
                    .name("ftll-app-update".into())
                    .spawn(move || match receiver.blocking_recv() {
                        Ok(Ok(zip)) => device.install_app(zip, build),
                        Ok(Err(error)) => {
                            *failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(error.message)
                        }
                        Err(_) => {
                            *failed.lock().unwrap_or_else(PoisonError::into_inner) =
                                Some(language.tr("the connection closed").into())
                        }
                    });
            }
            Update::Failed { request, error, .. } if *request == asking => {
                self.app_update.asking = None;
                self.app_update.installing = false;
                self.notice = Some(localized!(
                    language,
                    "Couldn't update the app: {}",
                    "No se pudo actualizar la aplicación: {}",
                    error.message
                ));
            }
            _ => {}
        }
    }

    /// The device's word on the bundle; `Some` hands back an event that isn't about it.
    pub(crate) fn app_update_device(&mut self, event: DeviceEvent) -> Option<DeviceEvent> {
        match event {
            DeviceEvent::BundledBuild(build) => self.app_update.bundled = build,
            DeviceEvent::AppInstalled(Ok(())) => self.app_update.quit = true,
            DeviceEvent::AppInstalled(Err(error)) if self.store.app_upgrade.is_some() => {
                self.app_update.installing = false;
                self.app_update.release_error = Some(error);
            }
            DeviceEvent::AppInstalled(Err(error)) => {
                self.app_update.installing = false;
                self.notice = Some(localized!(
                    self,
                    "Couldn't update the app: {error}",
                    "No se pudo actualizar la aplicación: {error}"
                ));
            }
            other => return Some(other),
        }
        None
    }
}

/// Also shown on a cold launch, before any fleet or project snapshot exists.
pub(crate) fn offer(s: &State, th: &Theme) -> Option<El> {
    let version = s.store.app_upgrade.as_ref()?;
    s.app_update.bundled.as_ref()?;
    let connected = matches!(s.store.connection, ftll_client::Connection::Connected { .. });
    if connected && s.app_update.deferred.as_ref() == Some(version) {
        return None;
    }
    let label = localized!(
        th,
        "Your construct runs a newer FTLL.",
        "Tu constructo usa una versión más reciente de FTLL."
    );
    let detail = if s.app_update.installing {
        localized!(
            th,
            "Updating to FTLL {version}…",
            "Actualizando a FTLL {version}…"
        )
    } else if let Some(error) = &s.app_update.release_error {
        localized!(
            th,
            "Couldn't update the app: {error}",
            "No se pudo actualizar la aplicación: {error}"
        )
    } else if connected {
        localized!(
            th,
            "FTLL {version} has downloaded. Restart this app when you’re ready.",
            "FTLL {version} está lista. Reinicia esta aplicación cuando quieras."
        )
    } else {
        localized!(
            th,
            "Install FTLL {version} from GitHub and restart to reconnect.",
            "Instala FTLL {version} desde GitHub y reinicia para volver a conectarte."
        )
    };
    Some(
        theme::motion::screen(row())
            .key("app-upgrade")
            .w_full()
            .center_y()
            .gap(space::X4)
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .gap(space::X1)
                    .child(
                        text::para(th, label, text::UI_STRONG)
                            .color(th.ink)
                            .wrap_anywhere(),
                    )
                    .child(theme::motion::words(
                        th,
                        text::para(th, detail, text::UI)
                            .key(format!(
                                "upgrade-state-{}-{}",
                                s.app_update.installing,
                                s.app_update.release_error.is_some()
                            ))
                            .color(th.ink2)
                            .wrap_anywhere(),
                    )),
            )
            .children((connected && !s.app_update.installing).then(|| {
                theme::button(
                    th,
                    "update-app-later",
                    &localized!(th, "Later", "Más tarde"),
                    Tone::Quiet,
                )
                .on_press(|s: &mut State| s.app_update.deferred = s.store.app_upgrade.clone())
            }))
            .children((!s.app_update.installing).then(|| {
                theme::button(
                    th,
                    "update-this-app",
                    &if connected {
                        localized!(th, "Restart to update", "Reiniciar para actualizar")
                    } else {
                        localized!(th, "Update this app", "Actualizar esta aplicación")
                    },
                    Tone::Primary,
                )
                .on_press(State::update_app)
            })),
    )
}

pub(crate) fn scene(s: &mut State) {
    s.app_update.bundled = Some("91d0e6a2c5f8".into());
    s.apply(Update::Disconnected {
        reason: "Version mismatch".into(),
    });
    s.apply(Update::AppUpgrade(Some("0.2.0".into())));
}

pub(crate) fn scene_staged(s: &mut State) {
    crate::scenes::empty(s);
    s.app_update.bundled = Some("91d0e6a2c5f8".into());
    s.apply(Update::AppUpgrade(Some("0.3.2".into())));
}

pub(crate) fn scene_installing(s: &mut State) {
    scene(s);
    s.app_update.installing = true;
}

pub(crate) fn scene_failed(s: &mut State) {
    scene(s);
    s.app_update_device(DeviceEvent::AppInstalled(Err(
        "The signature didn’t verify.".into()
    )));
}

/// The offer and the installing form, without downloading an update.
pub(crate) fn motion_scene(s: &mut State) {
    use crate::motion::{Feed, Step};
    scene(s);
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(|s| s.app_update.installing = true)),
        (1.1, Step::Act(|s| s.app_update.installing = false)),
    ]));
}

/// From the app's poll: a fetch that failed says so; an installed app quits this one.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let failed = s
        .app_update
        .failed
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(error) = failed {
        tx.animated();
        s.app_update.installing = false;
        s.notice = Some(localized!(
            s,
            "Couldn't update the app: {error}",
            "No se pudo actualizar la aplicación: {error}"
        ));
        return true;
    }
    if std::mem::take(&mut s.app_update.quit) {
        tx.quit();
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use ftll_client::{Budget, Device, Outbox};
    use ftll_protocol::lane::BlobId;
    use ftll_protocol::{ThreadId, machine::Fleet};

    use super::*;

    #[derive(Default)]
    struct Box1(Mutex<Vec<Command>>);

    impl Outbox for Box1 {
        fn send(&self, command: Command) -> RequestId {
            let mut sent = self.0.lock().unwrap();
            sent.push(command);
            RequestId(format!("r{}", sent.len()))
        }
        fn watch(&self, _: ThreadId) {}
        fn unwatch(&self, _: ThreadId) {}
        fn get_blob(&self, _: BlobId) -> Option<ftll_client::BlobResult<Vec<u8>>> {
            let (tx, rx) = tokio::sync::oneshot::channel();
            let _ = tx.send(Ok(b"zipped app".to_vec()));
            Some(rx)
        }
    }

    struct Installs(Mutex<std::sync::mpsc::Sender<(Vec<u8>, String)>>);

    impl Device for Installs {
        fn read(&self, _: u64, _: std::path::PathBuf, _: Budget) {}
        fn save_prefs(&self, _: String) {}
        fn install_cli(&self) {}
        fn install_app(&self, zip: Vec<u8>, build: String) {
            let _ = self.0.lock().unwrap().send((zip, build));
        }
    }

    #[test]
    fn a_refused_app_can_update_without_a_fleet_or_a_live_link() {
        use rune::{Env, Runtime};
        #[derive(Default)]
        struct DeviceLog(Mutex<Vec<String>>);
        impl Device for DeviceLog {
            fn read(&self, _: u64, _: std::path::PathBuf, _: Budget) {}
            fn save_prefs(&self, _: String) {}
            fn install_cli(&self) {}
            fn install_release(&self, version: String) -> Result<(), String> {
                self.0.lock().unwrap().push(version);
                Ok(())
            }
        }
        let device = Arc::new(DeviceLog::default());
        let mut s = State::default();
        scene(&mut s);
        s.device = Some(device.clone());
        let mut rt = Runtime::new(
            s,
            crate::view,
            (1180.0, 760.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.frame(0.0);
        assert!(rt.find("update-this-app").is_some());
        assert!(rt.find("contact-connecting").is_none());
        let label = |rt: &Runtime<State>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .and_then(|e| e.label)
                .unwrap()
        };
        assert_eq!(label(&rt, "connection-lamp"), "Your construct needs a newer app");
        assert_eq!(label(&rt, "chief-open"), "Construct, Offline");
        assert!(device.0.lock().unwrap().is_empty());
        rt.click("update-this-app");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("update-this-app").is_none());
        assert_eq!(label(&rt, "connection-lamp"), "Updating this app…");
        rt.update(|s, _| {
            s.apply(Update::Connecting);
            s.apply(Update::AppUpgrade(Some("0.2.0".into())));
            s.update_app();
            s.app_update_device(DeviceEvent::AppInstalled(Err("Invalid signature".into())));
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(*device.0.lock().unwrap(), ["0.2.0"]);
        assert_eq!(label(&rt, "connection-lamp"), "Your construct needs a newer app");
        assert!(!rt.state.app_update.quit);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref().is_some_and(|t| t.contains("Invalid signature")))
        );
        rt.click("update-this-app");
        rt.frame(1.0 / 60.0);
        assert_eq!(device.0.lock().unwrap().len(), 2);
        rt.update(|s, _| {
            s.app_update_device(DeviceEvent::AppInstalled(Ok(())));
            s.apply(Update::Connected {
                machine: "studio".into(),
                log: "live".into(),
            });
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.app_update.quit);
        assert!(rt.find("app-upgrade").is_none());

        // An offer on a live link waits for consent without taking the
        // Construct offline or asking it for a replacement bundle.
        rt.update(|s, _| {
            s.app_update = AppUpdate {
                bundled: Some("previous".into()),
                ..Default::default()
            };
            s.apply(Update::AppUpgrade(Some("0.3.0".into())));
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("update-this-app").is_some());
        assert!(!matches!(
            crate::connection::phase(&rt.state),
            crate::connection::Phase::UpdateRequired { .. }
        ));
        assert_eq!(device.0.lock().unwrap().len(), 2);
        rt.click("update-this-app");
        rt.frame(1.0 / 60.0);
        assert_eq!(device.0.lock().unwrap().last().unwrap(), "0.3.0");
        rt.update(|s, _| s.app_update.installing = false);
        rt.frame(1.0 / 60.0);
        rt.click("update-app-later");
        rt.update(|s, _| s.apply(Update::AppUpgrade(Some("0.3.0".into()))));
        rt.frame(1.0 / 60.0);
        assert!(rt.find("app-upgrade").is_none());
        assert!(updatable(&rt.state));
        assert_eq!(device.0.lock().unwrap().len(), 3);
    }

    /// The app on another build than its commander offers "Restart to update": it asks for the
    /// commander's bundle, hands the bytes to its device with the build they must be, and quits
    /// once the device says the new app is opening.
    #[test]
    fn an_app_on_another_build_takes_its_commanders_and_restarts() {
        let mut s = State::default();
        let (installed, installs) = std::sync::mpsc::channel();
        let (outbox, device) = (
            Arc::new(Box1::default()),
            Arc::new(Installs(Mutex::new(installed))),
        );
        s.outbox = Some(outbox.clone());
        s.device = Some(device.clone());
        let fleet = Fleet {
            commander: "c".into(),
            home: None,
            machines: Vec::new(),
            devices: Vec::new(),
            admin: true,
            ssh: Vec::new(),
            moves: Vec::new(),
            software: Some("ftll 0.1.0 (build 4f2a9c1e7b03)".into()),
            ..Default::default()
        };
        crate::machines::scenes::with_fleet(&mut s, fleet);
        assert!(!updatable(&s), "no bundle known yet");
        assert!(
            s.app_update_device(DeviceEvent::BundledBuild(Some("4f2a9c1e7b03".into())))
                .is_none()
        );
        assert!(!updatable(&s), "the same build");
        s.app_update_device(DeviceEvent::BundledBuild(Some("91d0e6a2c5f8".into())));
        assert!(updatable(&s));
        s.update_app();
        assert_eq!(
            outbox.0.lock().unwrap().last(),
            Some(&Command::Update(ftll_protocol::update::Command::App))
        );
        let reply = Update::Replied {
            request: RequestId("r1".into()),
            reply: Reply::AppBundle {
                blob: BlobId::parse(&"a".repeat(64)).unwrap(),
                size: 10,
                build: "4f2a9c1e7b03ff".into(),
            },
        };
        s.app_update_reply(&reply);
        // The fetch runs on a thread of its own; it hands over as soon as the bytes are there.
        let handed = installs.recv_timeout(std::time::Duration::from_secs(60)).unwrap();
        assert_eq!(handed, (b"zipped app".to_vec(), "4f2a9c1e7b03ff".to_owned()));
        s.app_update_device(DeviceEvent::AppInstalled(Ok(())));
        assert!(s.app_update.quit, "this app quits; the new one is opening");
    }
}
