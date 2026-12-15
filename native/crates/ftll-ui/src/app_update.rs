//! Self-update (U6): the app takes its commander's build. When the commander runs another build
//! than the `ftll` in the app's bundle, the menu and the palette offer "Restart to update": the
//! app asks for the commander's bundle (`update.app`), fetches it off the UI thread, and hands it to
//! its device (`ftll_client::app_update`), which swaps the bundle and opens the new app; this one
//! then quits. The UI never touches the bundle itself.

use crate::i18n::Translate;
use std::sync::{Arc, Mutex, PoisonError};

use ftll_client::{DeviceEvent, Update};
use ftll_protocol::{Command, Reply, RequestId};
use rune::Tx;

use crate::app::State;

#[derive(Debug, Default)]
pub struct AppUpdate {
    /// The build of the `ftll` in this app's bundle, as the device found it.
    pub bundled: Option<String>,
    /// `update.app` on its way.
    asking: Option<RequestId>,
    /// Fetching and installing; nothing more is asked meanwhile.
    pub installing: bool,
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
    /// Asks the commander for its app to restart on.
    pub fn update_app(&mut self) {
        if !updatable(self) || self.app_update.asking.is_some() {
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

/// From the app's poll: a fetch that failed says so; an installed app quits this one.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let failed = s
        .app_update
        .failed
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(error) = failed {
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
