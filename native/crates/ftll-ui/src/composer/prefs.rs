//! The composer's settings, kept on this machine by `ftll_client::Device`: how Return sends, what a
//! message does while the agent works, the model new threads start on, and stashed prompts.

use ftll_protocol::composer::Delivery;
use serde::{Deserialize, Serialize};

/// The most prompts the stash keeps; the oldest goes first.
pub const MAX_STASH: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendKey {
    /// Return sends; Shift+Return breaks a line.
    #[default]
    Enter,
    /// Return breaks a line; Cmd/Ctrl+Return sends.
    ModEnter,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub send_key: SendKey,
    /// N2: one model request after a completed turn in the open thread.
    pub suggestions: bool,
    /// What sending does while the agent works; the other is one modifier away.
    pub follow_up: FollowUp,
    /// `provider/model` for new threads, `None` for the backend's default.
    pub default_model: Option<String>,
    pub default_variant: Option<String>,
    /// Newest last.
    pub stash: Vec<String>,
}

/// [`Delivery`] with serde names of its own, so the file doesn't move with the wire format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowUp {
    #[default]
    Queue,
    Steer,
}

impl FollowUp {
    pub fn delivery(self) -> Delivery {
        match self {
            FollowUp::Queue => Delivery::Queue,
            FollowUp::Steer => Delivery::Steer,
        }
    }

    pub fn other(self) -> FollowUp {
        match self {
            FollowUp::Queue => FollowUp::Steer,
            FollowUp::Steer => FollowUp::Queue,
        }
    }
}

impl Prefs {
    /// Reads `json`, keeping defaults for anything missing or unreadable.
    pub fn parse(json: Option<&str>) -> Prefs {
        json.and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok())
            .and_then(|value| value.get("composer").cloned())
            .and_then(|composer| serde_json::from_value(composer).ok())
            .unwrap_or_default()
    }

    /// The whole preferences file, with these under `composer`.
    pub fn to_json(&self) -> String {
        serde_json::json!({ "composer": self }).to_string()
    }

    pub fn push_stash(&mut self, text: String) {
        self.stash.push(text);
        if self.stash.len() > MAX_STASH {
            self.stash.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_round_trip_and_survive_a_bad_file() {
        let prefs = Prefs {
            send_key: SendKey::ModEnter,
            suggestions: true,
            follow_up: FollowUp::Steer,
            default_model: Some("opencode/flash".into()),
            default_variant: Some("high".into()),
            stash: vec!["later".into()],
        };
        assert_eq!(Prefs::parse(Some(&prefs.to_json())), prefs);
        assert_eq!(Prefs::parse(Some("not json")), Prefs::default());
        assert_eq!(
            Prefs::parse(Some(r#"{"composer":{"send_key":"mod_enter"}}"#)).send_key,
            SendKey::ModEnter
        );
    }

    #[test]
    fn the_stash_keeps_the_newest_hundred() {
        let mut prefs = Prefs::default();
        for n in 0..=MAX_STASH {
            prefs.push_stash(n.to_string());
        }
        assert_eq!(prefs.stash.len(), MAX_STASH);
        assert_eq!(prefs.stash[0], "1");
    }
}
