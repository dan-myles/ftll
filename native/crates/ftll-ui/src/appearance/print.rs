//! Prepare the sidebar photograph and its contrast wash together. Until both
//! arrive the panel stays its own solid colour, including under the rows.
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc;

use ftll_client::userdata::print::Cache;
use ftll_design::theme::backdrop::{self, Backdrop, Frost, Picture};
use ftll_design::window::ChromeMaterial;
use rune::{Color, El, Pixels};

use crate::app::State;
use crate::theme::{Theme, parts, size};

// The panel has a fixed width. A photo's height follows that width, never the
// window or the scroll position. Only these discrete choices change the print.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Key(Picture, Frost, bool);

#[derive(Debug)]
struct Print {
    pixels: Pixels,
    wash: Color,
}

impl Key {
    fn load(self, th: Theme) -> Print {
        let Key(picture, frost, dark) = self;
        let b = Backdrop::Photo(picture);
        let (w, h) = picture.print_size(size::SIDEBAR);
        let slot = format!("{}-{}-{dark}-{w}x{h}", b.key(), frost.key());
        // Bump the revision when the print, frost or wash algorithm changes.
        let mut inputs = vec![1];
        let glass = th.on_glass();
        for c in [th.panel, glass.ink, glass.ink2, glass.ink3, th.float] {
            for channel in [c.r, c.g, c.b, c.a] {
                inputs.extend(channel.to_le_bytes());
            }
        }
        // Runtime tests exercise a cold worker without touching a user's data.
        let cache = if cfg!(test) {
            None
        } else {
            Cache::new(&slot, picture.png(), &inputs)
        };
        let len = w as usize * h as usize * 4;
        if let Some(mut bytes) = cache.as_ref().and_then(|c| c.read(len + 4)) {
            let alpha = f32::from_le_bytes(bytes[len..].try_into().unwrap());
            if (0.0..=1.0).contains(&alpha) {
                bytes.truncate(len);
                return Print {
                    pixels: Pixels::from_rgba(w, h, bytes),
                    wash: th.panel.alpha(alpha),
                };
            }
        }

        let wash = backdrop::row_wash(b, &th).expect("photographs have a wash");
        let mut bytes = backdrop::render(b, frost, &th, w, h);
        if let Some(cache) = cache {
            bytes.extend(wash.a.to_le_bytes());
            let _ = cache.write(&bytes);
            bytes.truncate(len);
        }
        Print {
            pixels: Pixels::from_rgba(w, h, bytes),
            wash,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Prints {
    ready: HashMap<Key, Print>,
    pending: RefCell<Option<mpsc::Receiver<(Key, Print)>>>,
}

impl Prints {
    pub(super) fn poll(&mut self) -> bool {
        let Some(rx) = self.pending.get_mut() else {
            return false;
        };
        match rx.try_recv() {
            Ok((key, print)) => {
                self.ready.insert(key, print);
                *self.pending.get_mut() = None;
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                *self.pending.get_mut() = None;
                false
            }
        }
    }

    fn get(&self, key: Key, th: Theme, wake: &rune::Waker) -> Option<&Print> {
        if let Some(print) = self.ready.get(&key) {
            return Some(print);
        }
        // One job at a time. A theme change during a load asks for the new
        // key on the frame woken by completion, never mounting the old one.
        let mut pending = self.pending.borrow_mut();
        if pending.is_none() {
            let (tx, rx) = mpsc::channel();
            let wake = wake.clone();
            if std::thread::Builder::new()
                .name("ftll-sidebar-print".into())
                .spawn(move || {
                    if tx.send((key, key.load(th))).is_ok() {
                        wake();
                    }
                })
                .is_ok()
            {
                *pending = Some(rx);
            }
        }
        None
    }
}

impl State {
    pub(crate) fn sidebar_print(&self, th: &Theme, height: f32) -> (Option<El>, Option<Color>) {
        let look = self.appearance.look;
        let Some(b) = look.sidebar_picture(th).filter(|_| !self.sidebar.closed) else {
            return (None, None);
        };
        let b = b.resolve(th.dark);
        if b == Backdrop::Lookout || look.chrome == ChromeMaterial::Frost {
            return (None, backdrop::row_wash(b, th));
        }
        let height = height - parts::L_BAR;
        if let Backdrop::Photo(picture) = b
            && let Some(wake) = &self.motion.waker
            && !rune::is_headless()
        {
            let key = Key(picture, look.frost, th.dark);
            let Some(print) = self.appearance.prints.get(key, *th, wake) else {
                // Keep the same hover and selection treatment during the reveal.
                return (None, Some(th.panel));
            };
            return (
                Some(backdrop::view_pixels(b, th, height, &print.pixels)),
                Some(print.wash),
            );
        }
        // Snapshots and design studies render the finished frame synchronously.
        (
            Some(backdrop::view(b, look.frost, th, size::SIDEBAR, height)),
            backdrop::row_wash(b, th),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{APP_LOOK, app, sidebar};
    use rune::{Env, Runtime};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn window() -> (Runtime<State>, mpsc::Receiver<()>) {
        let (tx, rx) = mpsc::channel();
        let mut state = sidebar::tests::big_shell(1000);
        state.appearance.look = APP_LOOK;
        state.appearance.look.backdrop = Some(Backdrop::Default);
        state.motion.waker = Some(Arc::new(move || {
            let _ = tx.send(());
        }));
        let mut rt = Runtime::new(state, app::view, (1440., 900.), Env::new(true, 2.));
        rt.poll = Some(app::poll);
        rt.set_system_reduced_motion(true);
        (rt, rx)
    }

    #[test]
    fn first_frame_is_plain_and_scrolling_keeps_the_matching_print() {
        let (mut rt, wake) = window();
        rt.frame(0.);
        assert!(rt.find("sidebar").is_some());
        assert!(rt.find("backdrop").is_none());
        // Switch before the first completion can be polled.
        wake.recv_timeout(Duration::from_secs(60)).unwrap();
        rt.set_system_dark(false);
        rt.frame(0.);
        assert!(rt.find("backdrop").is_none());
        wake.recv_timeout(Duration::from_secs(60)).unwrap();
        rt.frame(0.);
        assert!(rt.find("backdrop").is_some());
        let key = Key(Picture::SounionSunset, APP_LOOK.frost, false);
        let signature = |rt: &Runtime<State>| rt.state.appearance.prints.ready[&key].pixels.signature();
        let initial = signature(&rt);
        for _ in 0..12 {
            rt.wheel(160., 500., -240.);
            rt.frame(1. / 120.);
            assert_eq!(signature(&rt), initial);
        }
        rt.settle_all();
        rt.frame(1. / 120.);
        assert!(!rt.frame(1. / 120.));
        assert!(rt.next_wake().is_none());
        assert!(rt.state.appearance.prints.pending.borrow().is_none());
        assert!(wake.try_recv().is_err());
    }

    #[test]
    #[cfg_attr(
        debug_assertions,
        ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --lib sidebar_print_budget"
    )]
    fn sidebar_print_budget() {
        let (mut rt, wake) = window();
        let start = Instant::now();
        rt.frame(0.);
        let first = start.elapsed();
        wake.recv_timeout(Duration::from_secs(60)).unwrap();
        let ready = start.elapsed();
        let start = Instant::now();
        rt.frame(0.);
        let mount = start.elapsed();
        assert!(rt.find("backdrop").is_some());
        println!("sidebar print, 1k threads: first {first:?}, ready {ready:?}, mount {mount:?}");
        assert!(first < Duration::from_millis(500));
        assert!(mount < Duration::from_millis(8));
    }
}
