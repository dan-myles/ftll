//! The Outbox: what a swarm's PM tells or asks the user (`notify_user`), and the attention policy
//! that decides when the user hears of it. See `docs/COMMANDER.md` §3.3.
//!
//! A [`Notice`] has a [`Level`]. `silent` ones are only kept (the catch-up brief lists them),
//! `digest` ones are gathered into one notification per digest interval, and `attention` and
//! `urgent` ones join the decision queue ([`crate::queue`]). A notice may offer 2 to 6 options,
//! one recommended, and always takes a free-text answer too. The answer reaches the PM as an
//! inbox event (`outbox_answered`).
//!
//! The [`Policy`] comes from the commander's settings (`attention.*`) and the user's
//! do-not-disturb. Quiet hours and do-not-disturb hold back notifications only, never the queue.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{MachineId, ProjectId, ThreadId};
use crate::settings::Values;

/// The most bytes in a notice's title.
pub const MAX_TITLE: usize = 200;
/// The most bytes in a notice's body.
pub const MAX_BODY: usize = 4 * 1024;
/// A notice with options offers at least this many...
pub const MIN_OPTIONS: usize = 2;
/// ...and at most this many.
pub const MAX_OPTIONS: usize = 6;
/// The most bytes in one option.
pub const MAX_OPTION: usize = 200;
/// The most bytes in a dedupe key.
pub const MAX_DEDUPE: usize = 200;

/// How loudly a notice asks for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Kept for the record and the catch-up brief; never notifies.
    Silent,
    /// Gathered into one notification per digest interval.
    Digest,
    /// In the decision queue; notifies outside quiet hours.
    Attention,
    /// First in the decision queue; notifies in quiet hours too.
    Urgent,
}

impl Level {
    pub const ALL: [Level; 4] = [Level::Silent, Level::Digest, Level::Attention, Level::Urgent];

    pub fn name(self) -> &'static str {
        match self {
            Level::Silent => "silent",
            Level::Digest => "digest",
            Level::Attention => "attention",
            Level::Urgent => "urgent",
        }
    }

    pub fn parse(name: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|level| level.name() == name)
    }

    /// Whether it joins the decision queue.
    pub fn queued(self) -> bool {
        matches!(self, Level::Attention | Level::Urgent)
    }
}

crate::ids::id!(
    /// A notice in a swarm's Outbox.
    NoticeId
);

/// What a PM asks to tell the user, checked ([`Ask::check`]).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Ask {
    pub level: Option<Level>,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_card: Option<Box<crate::queue::Decision>>,
    /// Which option is recommended, by its place in `options`.
    #[serde(default)]
    pub recommended: Option<u32>,
    /// Notices with the same key inside the dedupe window are one notice.
    #[serde(default)]
    pub dedupe: Option<String>,
}

impl Ask {
    /// The ask, trimmed and inside the limits, or why not.
    pub fn check(mut self) -> Result<Ask, String> {
        self.title = self.title.trim().to_owned();
        self.body = self.body.trim().to_owned();
        if self.title.is_empty() || self.title.len() > MAX_TITLE || self.title.contains('\n') {
            return Err(format!("`title` is one line of 1 to {MAX_TITLE} bytes."));
        }
        if self.body.len() > MAX_BODY {
            return Err(format!("`body` is at most {MAX_BODY} bytes."));
        }
        self.options = self.options.iter().map(|o| o.trim().to_owned()).collect();
        if !self.options.is_empty() {
            if !(MIN_OPTIONS..=MAX_OPTIONS).contains(&self.options.len()) {
                return Err(format!(
                    "Give no options, or {MIN_OPTIONS} to {MAX_OPTIONS} of them."
                ));
            }
            if self
                .options
                .iter()
                .any(|o| o.is_empty() || o.len() > MAX_OPTION || o.contains('\n'))
            {
                return Err(format!("Each option is one line of 1 to {MAX_OPTION} bytes."));
            }
            let mut seen = std::collections::HashSet::new();
            if !self.options.iter().all(|o| seen.insert(o.to_lowercase())) {
                return Err("The options must differ.".into());
            }
            match self.recommended {
                Some(n) if (n as usize) < self.options.len() => {}
                _ => {
                    return Err(format!(
                        "Mark one option recommended: `recommended` is its place in `options`, 0 to {}.",
                        self.options.len() - 1
                    ));
                }
            }
        } else if self.recommended.is_some() {
            return Err("`recommended` needs `options`.".into());
        }
        self.dedupe = self.dedupe.map(|d| d.trim().to_owned()).filter(|d| !d.is_empty());
        if self.dedupe.as_ref().is_some_and(|d| d.len() > MAX_DEDUPE) {
            return Err(format!("`dedupe` is at most {MAX_DEDUPE} bytes."));
        }
        Ok(self)
    }

    /// Its level, `attention` when none was given.
    pub fn level(&self) -> Level {
        self.level.unwrap_or(Level::Attention)
    }
}

/// A notice from a swarm, waiting for the user or answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub id: NoticeId,
    pub project: ProjectId,
    /// The PM thread that sent it, which its answer goes back to.
    pub thread: ThreadId,
    pub machine: MachineId,
    pub level: Level,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_card: Option<Box<crate::queue::Decision>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedupe: Option<String>,
    /// How many more times it was sent inside the dedupe window.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub repeats: u32,
    pub at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<Millis>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Notice {
    /// Whether it waits for an answer, not just to be seen.
    pub fn asks(&self) -> bool {
        !self.options.is_empty()
    }
}

/// How often the user is told of things.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Only urgent things notify; the rest wait in the queue and the digest.
    Quiet,
    /// Urgent and attention notify; digest ones are gathered.
    #[default]
    Balanced,
    /// Digest ones notify one by one too.
    Active,
}

impl Mode {
    pub fn parse(name: &str) -> Mode {
        match name {
            "quiet" => Mode::Quiet,
            "active" => Mode::Active,
            _ => Mode::Balanced,
        }
    }
}

/// Quiet hours, as minutes of the day in the policy's timezone. `from` after `to` runs past
/// midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct QuietHours {
    pub from: u16,
    pub to: u16,
}

impl QuietHours {
    /// Whether minute `at` of the day is inside.
    pub fn contains(self, at: u16) -> bool {
        match self.from.cmp(&self.to) {
            std::cmp::Ordering::Less => (self.from..self.to).contains(&at),
            std::cmp::Ordering::Greater => at >= self.from || at < self.to,
            std::cmp::Ordering::Equal => false,
        }
    }
}

/// `"22:00"` as minute 1320 of the day.
pub fn parse_clock(text: &str) -> Option<u16> {
    let (h, m) = text.trim().split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 {
        return None;
    }
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Whether `text` could name a timezone (`Europe/Berlin`, `UTC`); empty is the commander's own.
pub fn is_timezone(text: &str) -> bool {
    text.len() <= 64
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b))
        && !text.starts_with('/')
        && !text.contains("..")
}

/// The settings keys of the attention policy (`docs/COMMANDER.md` §3.3).
pub mod keys {
    pub const MODE: &str = "attention.mode";
    pub const DIGEST: &str = "attention.digest_minutes";
    pub const DEDUPE: &str = "attention.dedupe_minutes";
    pub const QUIET: &str = "attention.quiet_hours";
    pub const QUIET_FROM: &str = "attention.quiet_from";
    pub const QUIET_TO: &str = "attention.quiet_to";
    pub const TIMEZONE: &str = "attention.timezone";
    pub const AWAY: &str = "attention.away_minutes";
}

/// The attention policy, from the commander's settings.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Policy {
    pub mode: Mode,
    pub digest_minutes: u32,
    pub dedupe_minutes: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet: Option<QuietHours>,
    /// An IANA name; empty is the commander's own timezone.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub timezone: String,
    /// How long the user is away before the catch-up brief shows.
    pub away_minutes: u32,
}

impl Default for Policy {
    fn default() -> Self {
        Policy::resolve(&Values::default())
    }
}

impl Policy {
    /// The policy `values` set, everywhere (no machine or project overrides it).
    pub fn resolve(values: &Values) -> Policy {
        let get = |key: &str| values.resolve(key, None, None).value;
        let int = |key: &str| get(key).as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        let text = |key: &str| get(key).as_str().unwrap_or_default().to_owned();
        let quiet = get(keys::QUIET)
            .as_bool()
            .unwrap_or(false)
            .then(|| {
                Some(QuietHours {
                    from: parse_clock(&text(keys::QUIET_FROM))?,
                    to: parse_clock(&text(keys::QUIET_TO))?,
                })
            })
            .flatten();
        Policy {
            mode: Mode::parse(&text(keys::MODE)),
            digest_minutes: int(keys::DIGEST).max(1),
            dedupe_minutes: int(keys::DEDUPE),
            quiet,
            timezone: text(keys::TIMEZONE),
            away_minutes: int(keys::AWAY).max(1),
        }
    }

    pub fn digest_ms(&self) -> Millis {
        Millis::from(self.digest_minutes) * 60_000
    }

    pub fn dedupe_ms(&self) -> Millis {
        Millis::from(self.dedupe_minutes) * 60_000
    }

    pub fn away_ms(&self) -> Millis {
        Millis::from(self.away_minutes) * 60_000
    }

    /// Whether something at `level` notifies when notifications are `held` or not. Urgent
    /// breaks quiet hours, never do-not-disturb.
    pub fn notifies(&self, level: Level, held: Option<Held>) -> bool {
        match (level, held) {
            (Level::Silent, _) => false,
            (_, Some(Held::Dnd { .. })) => false,
            (Level::Urgent, _) => true,
            (_, Some(Held::Quiet { .. })) => false,
            (Level::Attention, None) => self.mode != Mode::Quiet,
            (Level::Digest, None) => self.mode == Mode::Active,
        }
    }
}

/// Why notifications are held back now, and until when.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "held", rename_all = "snake_case")]
pub enum Held {
    /// Inside quiet hours. Urgent things still notify.
    Quiet { until: Millis },
    /// Do not disturb, which the user set. Nothing notifies.
    Dnd { until: Millis },
}

impl Held {
    pub fn until(self) -> Millis {
        match self {
            Held::Quiet { until } | Held::Dnd { until } => until,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ask_has_two_to_six_options_one_recommended() {
        let ask = |options: &[&str], recommended: Option<u32>| Ask {
            level: Some(Level::Attention),
            title: " Ship it? ".into(),
            options: options.iter().map(|s| s.to_string()).collect(),
            recommended,
            ..Ask::default()
        };
        let checked = ask(&["Ship", " Wait "], Some(0)).check().unwrap();
        assert_eq!(
            (checked.title.as_str(), checked.options[1].as_str()),
            ("Ship it?", "Wait")
        );
        assert!(ask(&["Ship"], Some(0)).check().is_err(), "one option");
        assert!(
            ask(&["a", "b", "c", "d", "e", "f", "g"], Some(0))
                .check()
                .is_err()
        );
        assert!(ask(&["a", "b"], None).check().is_err(), "none recommended");
        assert!(ask(&["a", "b"], Some(2)).check().is_err());
        assert!(ask(&["a", "A"], Some(0)).check().is_err(), "the same twice");
        assert!(ask(&[], None).check().is_ok(), "a notice that only tells");
        assert!(ask(&[], Some(0)).check().is_err());
    }

    #[test]
    fn quiet_hours_hold_attention_but_not_urgent_and_dnd_holds_both() {
        let night = QuietHours {
            from: 22 * 60,
            to: 7 * 60,
        };
        assert!(night.contains(23 * 60) && night.contains(60) && !night.contains(12 * 60));
        assert_eq!(parse_clock("7:05"), Some(425));
        assert_eq!(parse_clock("24:00"), None);
        let policy = Policy::default();
        let quiet = Some(Held::Quiet { until: 0 });
        let dnd = Some(Held::Dnd { until: 0 });
        assert!(policy.notifies(Level::Attention, None));
        assert!(!policy.notifies(Level::Attention, quiet));
        assert!(policy.notifies(Level::Urgent, quiet));
        assert!(!policy.notifies(Level::Urgent, dnd));
        assert!(!policy.notifies(Level::Digest, None), "balanced gathers digests");
        let quiet_mode = Policy {
            mode: Mode::Quiet,
            ..Policy::default()
        };
        assert!(!quiet_mode.notifies(Level::Attention, None));
    }
}
