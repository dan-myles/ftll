//! Read aloud and dictation (N2), through the host's speech: the app never touches the system
//! itself. The desktop host speaks with macOS's own synthesizer and starts macOS dictation in
//! the focused field; a host without speech leaves [`SpeechUi::sink`] empty and both buttons hide.
//!
//! A finished turn's end has Read aloud beside Copy: it reads the reply as plain words (code
//! blocks named, not spelled out) and turns into Stop while it reads. The composer has Dictate,
//! which focuses the field and then asks the host to start dictating into it.

use crate::i18n::Translate;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ftll_protocol::{RunId, TurnItemBody};
use rune::{El, Tx, el, row};

use crate::app::State;
use crate::theme::{Theme, icon, motion, parts, radius, size, text};

/// The longest text read in one go, in characters: past it the reply is cut where a sentence ends.
pub const MAX_SPOKEN: usize = 20_000;

/// How often a reading is checked for having ended, while one is on.
const CHECK: Duration = Duration::from_millis(250);
const READING: rune::WakeKey = rune::WakeKey::new(u64::from_be_bytes(*b"read-out"));

/// What the platform does for speech. Calls come on the UI thread.
pub trait Speech: Send + Sync {
    /// Read `text` aloud, stopping anything read before.
    fn speak(&self, text: &str);
    /// The current voice's rate in words per minute.
    fn rate(&self) -> f32;
    fn set_rate(&self, words_per_minute: f32);
    fn pause(&self, paused: bool);
    fn stop(&self);
    /// Whether it is still reading.
    fn speaking(&self) -> bool;
    /// Start the system's dictation into the focused text field.
    fn dictate(&self);
}

/// A [`Speech`] that keeps what it was asked, for tests and scenes. It reads until stopped.
#[derive(Debug, Default)]
pub struct Recorder {
    pub spoken: Mutex<Vec<String>>,
    pub dictations: Mutex<usize>,
    reading: Mutex<bool>,
    paused: Mutex<bool>,
    rate: Mutex<Option<f32>>,
}

impl Recorder {
    /// The reading comes to its end, as the synthesizer's would.
    pub fn finish(&self) {
        *lock(&self.reading) = false;
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Speech for Recorder {
    fn speak(&self, text: &str) {
        lock(&self.spoken).push(text.to_owned());
        *lock(&self.reading) = true;
    }

    fn rate(&self) -> f32 {
        lock(&self.rate).unwrap_or(180.)
    }

    fn set_rate(&self, words_per_minute: f32) {
        *lock(&self.rate) = Some(words_per_minute);
    }

    fn pause(&self, paused: bool) {
        *lock(&self.paused) = paused;
    }

    fn stop(&self) {
        *lock(&self.reading) = false;
    }

    fn speaking(&self) -> bool {
        *lock(&self.reading)
    }

    fn dictate(&self) {
        *lock(&self.dictations) += 1;
    }
}

#[derive(Default)]
pub struct SpeechUi {
    pub sink: Option<Arc<dyn Speech>>,
    /// The turn being read aloud.
    pub reading: Option<RunId>,
    playback: Playback,
    check_at: Option<f64>,
    /// Dictate was pressed: dictation starts once the field has focus, on the next frame.
    dictate: bool,
}

/// AppKit reports completion and the voice rate, but no media duration. Count
/// spoken words at that rate for the estimate. The stop signal always wins.
#[derive(Default)]
struct Playback {
    base_rate: f32,
    speed: usize,
    paused: bool,
    elapsed: f64,
    spoken: f64,
    words: usize,
    last: Option<f64>,
}

const SPEEDS: [f32; 4] = [1., 1.25, 1.5, 0.75];
const BARS: usize = 26;

impl Playback {
    fn words_per_second(&self) -> f64 {
        f64::from(self.base_rate * SPEEDS[self.speed]) / 60.
    }

    fn estimate(&self) -> f64 {
        self.elapsed + (self.words as f64 - self.spoken).max(0.) / self.words_per_second()
    }

    fn progress(&self) -> usize {
        ((self.spoken / self.words.max(1) as f64) * BARS as f64)
            .floor()
            .min(BARS as f64) as usize
    }
}

/// `markdown` as words to say: fences named rather than read symbol by symbol, link targets,
/// emphasis marks, headings' hashes and table rules left out.
pub fn plain(locale: crate::theme::Language, markdown: &str) -> String {
    let mut out = String::new();
    let mut fence: Option<String> = None;
    let mut formula = false;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        // Display math: named, as a code block is.
        if trimmed.trim_end() == "$$" {
            if !formula {
                out.push_str("A formula.\n");
            }
            formula = !formula;
            continue;
        }
        if formula {
            continue;
        }
        if let Some(open) = &fence {
            if trimmed.starts_with(open.as_str()) {
                fence = None;
            }
            continue;
        }
        if let Some(mark) = ['`', '~']
            .into_iter()
            .find(|m| trimmed.starts_with(&m.to_string().repeat(3)))
        {
            let run: String = trimmed.chars().take_while(|c| *c == mark).collect();
            let language = trimmed[run.len()..].split_whitespace().next().unwrap_or("");
            if language.is_empty() {
                out.push_str(locale.tr("A code block."));
            } else {
                out.push_str(locale.tr("A code block in "));
                out.push_str(language);
                out.push('.');
            }
            out.push('\n');
            fence = Some(run);
            continue;
        }
        // A table's rule row says nothing.
        if trimmed.starts_with('|') && trimmed.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
            continue;
        }
        let body = trimmed.trim_start_matches(['#', '>']).trim_start();
        let body = ["- [ ] ", "- [x] ", "- ", "* "]
            .into_iter()
            .find_map(|p| body.strip_prefix(p))
            .unwrap_or(body);
        out.push_str(&inline(body));
        out.push('\n');
    }
    let out = out.trim().to_owned();
    let Some((cut, _)) = out.char_indices().nth(MAX_SPOKEN) else {
        return out;
    };
    let end = out[..cut].rfind(['.', '\n']).map_or(cut, |i| i + 1);
    out[..end].to_owned()
}

/// A line's inline marks gone: `[text](url)` says its text; `$…$` math says its words; `*`, `_`
/// and `` ` `` go; table cells' bars become pauses.
fn inline(line: &str) -> String {
    let line = &math_words(line);
    let mut out = String::with_capacity(line.len());
    let mut rest = line.as_str();
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let link = after
            .find("](")
            .and_then(|mid| after[mid + 2..].find(')').map(|end| (mid, mid + 2 + end)));
        match link {
            Some((mid, end)) => {
                out.push_str(&after[..mid]);
                rest = &after[end + 1..];
            }
            None => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.chars()
        .map(|c| if c == '|' { ',' } else { c })
        .filter(|c| !matches!(c, '*' | '_' | '`'))
        .collect::<String>()
        .trim_matches([',', ' '])
        .to_owned()
}

/// Inline `$…$` math as words: `\text{ms}` says "ms", spacing and other commands and braces go.
/// A `$` that can't open or close math (a price, `$5 and $10`) stays as written.
fn math_words(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('$') {
        let after = &rest[open + 1..];
        let opens = after
            .chars()
            .next()
            .is_some_and(|c| !c.is_whitespace() && c != '$');
        let close = after.find('$').filter(|&end| {
            let before = after[..end].chars().last();
            let next = after[end + 1..].chars().next();
            opens
                && end > 0
                && before.is_some_and(|c| !c.is_whitespace())
                && !next.is_some_and(|c| c.is_ascii_digit())
        });
        let Some(end) = close else {
            out.push_str(&rest[..=open]);
            rest = after;
            continue;
        };
        out.push_str(&rest[..open]);
        out.push_str(&detex(&after[..end]));
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn detex(tex: &str) -> String {
    let mut out = String::with_capacity(tex.len());
    let mut chars = tex.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let name: String =
                    std::iter::from_fn(|| chars.next_if(|c| c.is_ascii_alphabetic())).collect();
                if name.is_empty() {
                    // `\,` and kin: a thin space.
                    chars.next();
                    out.push(' ');
                }
            }
            '{' | '}' => {}
            c => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl State {
    /// Read the turn `run`'s reply aloud, or stop when it is the one being read.
    pub fn read_aloud(&mut self, run: RunId) {
        let Some(sink) = self.speech.sink.clone() else {
            return;
        };
        if self.speech.reading.as_ref() == Some(&run) {
            sink.stop();
            self.speech.reading = None;
            self.transcript.epoch += 1;
            return;
        }
        let Some(view) = self.thread() else { return };
        let reply = view
            .items
            .iter()
            .filter(|i| i.run.as_ref() == Some(&run) && i.parent.is_none())
            .filter_map(|i| match &i.body {
                TurnItemBody::AssistantMessage { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let words = plain(self.language(), &reply);
        if words.is_empty() {
            self.transcript.toast = Some(self.tr("This turn has no reply to read").into());
            return;
        }
        let base = self.speech.playback.base_rate;
        let base_rate = if base > 0. { base } else { sink.rate() };
        if base_rate > 0. {
            self.speech.playback = Playback {
                base_rate,
                words: words.split_whitespace().count(),
                ..Default::default()
            };
            sink.set_rate(base_rate);
        }
        sink.speak(&words);
        self.speech.reading = Some(run);
        self.transcript.epoch += 1;
    }

    fn toggle_reading(&mut self) {
        if let Some(sink) = &self.speech.sink {
            let p = &mut self.speech.playback;
            p.paused = !p.paused;
            p.last = None;
            sink.pause(p.paused);
        }
    }

    fn cycle_reading_speed(&mut self) {
        if let Some(sink) = &self.speech.sink {
            let p = &mut self.speech.playback;
            p.speed = (p.speed + 1) % SPEEDS.len();
            sink.set_rate(p.base_rate * SPEEDS[p.speed]);
        }
    }

    /// Dictate: the field takes focus now, and dictation starts on the next frame.
    pub fn dictate(&mut self, tx: &mut Tx) {
        if self.speech.sink.is_none() {
            return;
        }
        tx.focus("composer-input", false);
        self.speech.dictate = true;
        tx.animated();
    }
}

/// Starts dictation once asked, and notices a reading's end. True when the view changed.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let Some(sink) = s.speech.sink.clone() else {
        return false;
    };
    if std::mem::take(&mut s.speech.dictate) {
        sink.dictate();
    }
    if s.speech.reading.is_none() || s.speech.playback.paused {
        if s.speech.check_at.take().is_some() {
            tx.cancel_wake(READING);
        }
        return false;
    }
    let playback = &mut s.speech.playback;
    if sink.speaking() {
        if s.speech.check_at.is_none_or(|due| now >= due) {
            let due = now + CHECK.as_secs_f64();
            s.speech.check_at = Some(due);
            tx.wake_at_key(READING, due);
        }
        let before = (playback.elapsed as u64, playback.progress());
        if let Some(last) = playback.last.replace(now) {
            let dt = (now - last).max(0.);
            playback.elapsed += dt;
            playback.spoken += dt * playback.words_per_second();
        }
        return (playback.elapsed as u64, playback.progress()) != before;
    }
    s.speech.reading = None;
    s.speech.check_at = None;
    tx.cancel_wake(READING);
    // The turn's end row draws Read aloud again. Motion (A1): Stop gives way to it as motion,
    // though no input caused it.
    s.transcript.epoch += 1;
    tx.animated();
    true
}

/// Transport above the composer stays in reach while the user reads another part of the reply.
pub fn transport(s: &State, th: &Theme) -> Option<El> {
    let run = s.speech.reading.clone()?;
    let p = &s.speech.playback;
    if p.base_rate <= 0. {
        return None;
    }
    let time = |seconds: u64| format!("{}:{:02}", seconds / 60, seconds % 60);
    let (glyph, label) = if p.paused {
        (
            parts::Glyph::Play,
            localized!(th, "Resume reading", "Reanudar lectura"),
        )
    } else {
        (
            parts::Glyph::Pause,
            localized!(th, "Pause reading", "Pausar lectura"),
        )
    };
    let filled = p.progress();
    let pause = motion::hover(
        row()
            .key("reading-pause")
            .role("button")
            .label(label)
            .hit()
            .focusable(true)
            .size(size::ICON_BUTTON, size::ICON_BUTTON)
            .center(),
        th.hover,
    )
    .press_fill(th.select)
    .child(motion::swap(
        "reading-toggle",
        p.paused,
        parts::glyph_sized(glyph, th.ink3, 16.),
    ))
    .on_press(State::toggle_reading);
    let speed = parts::Button::new(format!("{}×", SPEEDS[p.speed]))
        .build(th)
        .key("reading-speed")
        .on_press(State::cycle_reading_speed);
    Some(motion::above_controls(
        th,
        row()
            .key("reading-transport")
            .w_full()
            .max_w(size::MEASURE)
            .center_y()
            .gap(10.)
            .child(pause)
            .child(text::line(th, time(p.elapsed as u64), text::TURN_META).color(th.ink3))
            .child(row().grow(1.).shrink().gap(3.).children((0..BARS).map(|i| {
                el().grow(1.).h(12.).motion(motion::SNAP).fill(if i < filled {
                    th.live
                } else {
                    th.line_strong
                })
            })))
            .child(
                text::line(
                    th,
                    format!("≈{}", time(p.estimate().ceil() as u64)),
                    text::TURN_META,
                )
                .color(th.ink3),
            )
            .child(speed)
            .child(
                parts::icon_button(th, &icon::X, th.tr("Stop reading"))
                    .key("reading-stop")
                    .on_press(move |s: &mut State| s.read_aloud(run.clone())),
            ),
    ))
}

/// Read aloud, or Stop while this turn is read, for a turn's end; none without speech.
pub fn read_button(s: &State, th: &Theme, run: &RunId) -> Option<El> {
    s.speech.sink.as_ref()?;
    let reading = s.speech.reading.as_ref() == Some(run);
    let (glyph, label) = if reading {
        (&icon::STOP, th.tr("Stop reading"))
    } else {
        (&icon::VOLUME_2, th.tr("Read aloud"))
    };
    let run = run.clone();
    Some(
        parts::icon_button_at(th, glyph, label, size::CHIP)
            .key(format!("read-{run}"))
            .on_press(move |s: &mut State| s.read_aloud(run.clone())),
    )
}

/// Dictate, beside Attach; none without speech.
pub fn dictate_button(s: &State, th: &Theme) -> Option<El> {
    s.speech.sink.as_ref()?;
    Some(
        motion::hover(
            row()
                .key("dictate")
                .role("button")
                .label(th.tr("Dictate"))
                .help(th.tr("Dictate"))
                .hit()
                .focusable(true)
                .size(size::PILL, size::PILL)
                .center()
                .radius(radius::CHIP),
            th.hover,
        )
        .child(icon::small(&icon::MIC, th.ink2))
        .on_press_tx(|s: &mut State, tx: &mut Tx| s.dictate(tx)),
    )
}

/// A reply being read aloud, with Dictate in the composer: the host's speech as a recorder.
pub fn scene_reading(s: &mut State) {
    crate::thread::scenes::diagrams(s);
    s.speech.sink = Some(Arc::new(Recorder::default()));
    s.read_aloud("r1".into());
}

/// Listen while the sidebar opens and the fork returns to one column.
/// Pause the clock, change rate, resume, then stop with the split restored.
pub fn side_playback(s: &mut State) {
    use crate::motion::{Feed, Step};
    crate::windows::nested_scene(s);
    s.speech.sink = Some(Arc::new(Recorder::default()));
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(|s| s.read_aloud("local".into()))),
        (1.1, Step::Act(State::toggle_reading)),
        (1.8, Step::Act(State::cycle_reading_speed)),
        (2.5, Step::Act(State::toggle_sidebar)),
        (3.2, Step::Act(State::toggle_reading)),
        (3.9, Step::Act(State::toggle_sidebar)),
        (4.6, Step::Act(|s| s.read_aloud("local".into()))),
    ]));
}

#[cfg(test)]
mod tests;
