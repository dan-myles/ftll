//! Setup: what onboarding asks of a fleet (`docs/ONBOARDING.md`).
//!
//! - `setup.state` and `setup.save`: where onboarding is, kept on the commander so a crash or a
//!   restart opens it again at the step the user left, with what each settled step settled.
//! - `setup.doctor` and `setup.fix`: the agent check `ftll doctor` makes, run on a machine (the
//!   home satellite unless one is named), and the one fix each failure offers.
//! - `setup.import_scan` and `setup.import_apply`: `ftll loadout import` from the app. The scan
//!   reads the commander machine's Claude Code, OpenCode, Codex and Cursor setups and writes
//!   nothing; the apply copies only the items the user kept into a loadout. A secret's value never
//!   leaves the commander: the scan names it and says whether a value was found.
//!
//! Wire names are dotted under `setup.`.

use serde::{Deserialize, Serialize};

use crate::MachineId;

/// The most facts a saved progress keeps, and the longest fact.
pub const MAX_FACTS: usize = 16;
pub const MAX_FACT: usize = 200;
/// The most items one import names.
pub const MAX_ITEMS: usize = 512;

/// Onboarding's steps, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    #[default]
    Welcome,
    /// This Mac is the commander, or it joins one.
    Commander,
    /// `ftll doctor`'s agent checks.
    Agent,
    // BYOK (K1)
    /// Connecting an account (a key, a subscription, an endpoint), optional.
    Accounts,
    /// `ftll loadout import`.
    Import,
    /// Executor, or MCP servers per machine.
    Tools,
    /// The first project.
    Project,
    /// Another machine, optional.
    Machines,
    Done,
}

impl Step {
    pub const ALL: [Step; 9] = [
        Step::Welcome,
        Step::Commander,
        Step::Agent,
        // BYOK (K1)
        Step::Accounts,
        Step::Import,
        Step::Tools,
        Step::Project,
        Step::Machines,
        Step::Done,
    ];

    pub fn next(self) -> Step {
        let at = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(at + 1).min(Self::ALL.len() - 1)]
    }

    pub fn previous(self) -> Step {
        let at = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[at.saturating_sub(1)]
    }
}

/// What a settled step settled, in the user's words: "stapler is the commander".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub step: Step,
    pub text: String,
}

/// Where onboarding is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Progress {
    /// The step to open on.
    pub step: Step,
    /// Onboarding ran to the end, or the user left it; the app opens normally.
    pub finished: bool,
    /// What each settled step settled, at most one per step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<Fact>,
    /// When it was last saved; `None` when it never was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved: Option<crate::Millis>,
    // Dogfood follow-ups (F3)
    /// The commander's FTLL folder as onboarding names it (`~/.ftll`, or `FTLL_DATA_DIR`), filled
    /// in replies; a saved progress never keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

impl Progress {
    pub fn fact(&self, step: Step) -> Option<&str> {
        self.facts
            .iter()
            .find(|f| f.step == step)
            .map(|f| f.text.as_str())
    }

    /// Whether this progress is small enough to keep.
    pub fn validate(&self) -> Result<(), String> {
        if self.facts.len() > MAX_FACTS {
            return Err(format!("at most {MAX_FACTS} facts"));
        }
        if let Some(fact) = self.facts.iter().find(|f| f.text.len() > MAX_FACT) {
            return Err(format!("a fact is over {MAX_FACT} bytes: {:?}", fact.step));
        }
        Ok(())
    }
}

/// How one check went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Ok,
    /// Worth knowing; FTLL runs.
    Note,
    Fail,
}

/// What FTLL can do about a failed check, run on the machine that failed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fix {
    /// `npm install --global @opencode/cli@<pinned>`, then start OpenCode again.
    InstallOpenCode,
    /// Stop OpenCode's server and start it again.
    RestartOpenCode,
}

/// One check, as `ftll doctor` would say it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    /// `opencode`, `server`, `models`, `data`: stable, for the app to place it.
    pub id: String,
    pub verdict: Verdict,
    /// What was found, in a sentence.
    pub sentence: String,
    /// The one thing to do about it, in a sentence, when it isn't fine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// The fix FTLL can run for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
}

/// A machine's agent check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub machine: MachineId,
    pub checks: Vec<Check>,
    /// The agent harness and its version when its server answered: `OpenCode 2.4.6`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
}

impl Report {
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|c| c.verdict != Verdict::Fail)
    }

    /// The first failed check: the one the app puts first.
    pub fn first_failure(&self) -> Option<&Check> {
        self.checks.iter().find(|c| c.verdict == Verdict::Fail)
    }
}

/// Where an agent setup comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Claude,
    OpenCode,
    Codex,
    Cursor,
}

impl Source {
    pub const ALL: [Source; 4] = [Source::Claude, Source::OpenCode, Source::Codex, Source::Cursor];

    pub fn name(self) -> &'static str {
        match self {
            Source::Claude => "Claude Code",
            Source::OpenCode => "OpenCode",
            Source::Codex => "Codex",
            Source::Cursor => "Cursor",
        }
    }
}

/// A value that looks like a secret, named, never shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundSecret {
    /// `GITHUB_TOKEN`: stored as `secret:GITHUB_TOKEN` on the commander.
    pub name: String,
    /// Where it was: "env GITHUB_TOKEN of mcp:github".
    pub what: String,
    /// A value was found here (not only a variable's name with no value set).
    pub has_value: bool,
}

/// One thing the scan found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub source: Source,
    /// The loadout item it becomes: `mcp:github`, `skill:review`, `rule:claude-md`.
    pub item: String,
    /// The file it came from, with the home folder as `~`.
    pub from: String,
    /// A line on what it is: "local: npx -y server", "3 files, 12 KB".
    pub detail: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<FoundSecret>,
}

impl Found {
    /// `mcp`, `skill`, `agent`, `rule`: the kind in the item's reference.
    pub fn kind(&self) -> &str {
        self.item.split_once(':').map_or("", |(kind, _)| kind)
    }
}

/// What an import would copy, read from the commander machine. Nothing was written.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Scan {
    /// The machine whose files were read.
    pub machine: String,
    pub found: Vec<Found>,
    /// What was skipped, and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// What an import copied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Imported {
    /// The loadout the items went into.
    pub loadout: String,
    pub items: Vec<String>,
    /// Secrets stored encrypted on the commander.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stored: Vec<String>,
    /// Secrets named but with no value here, to set later.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unset: Vec<String>,
}

/// The loadout onboarding imports into, and assigns everywhere.
pub const LOADOUT: &str = "imported";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Replies [`Reply::Progress`].
    #[serde(rename = "setup.state")]
    State,
    /// Keep `progress`. Replies [`Reply::Progress`] with it as kept.
    #[serde(rename = "setup.save")]
    Save { progress: Progress },
    /// The agent check on `machine` (the home satellite when `None`). Replies [`Reply::Report`].
    #[serde(rename = "setup.doctor")]
    Doctor {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
    },
    /// Run `fix` on `machine` (the home satellite when `None`), then check again. Replies
    /// [`Reply::Report`]; a fix that fails is an error saying what happened.
    #[serde(rename = "setup.fix")]
    Fix {
        fix: Fix,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
    },
    /// What `sources` hold on the commander machine. Writes nothing. Replies [`Reply::Scan`].
    #[serde(rename = "setup.import_scan")]
    ImportScan { sources: Vec<Source> },
    /// Scan `sources` again and copy the found items named in `items` (references, as the scan
    /// gave them) into the loadout [`LOADOUT`], with their secrets, then assign it everywhere.
    /// An item no longer found is skipped. Replies [`Reply::Imported`].
    #[serde(rename = "setup.import_apply")]
    ImportApply {
        sources: Vec<Source>,
        items: Vec<String>,
    },
}

impl Command {
    /// Whether a satellite runs it, rather than the commander.
    pub fn on_machine(&self) -> Option<Option<&MachineId>> {
        match self {
            Command::Doctor { machine } | Command::Fix { machine, .. } => Some(machine.as_ref()),
            _ => None,
        }
    }

    pub fn changes(&self) -> bool {
        !matches!(
            self,
            Command::State | Command::Doctor { .. } | Command::ImportScan { .. }
        )
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Command::Save { progress } => progress.validate(),
            Command::ImportApply { items, .. } if items.len() > MAX_ITEMS => {
                Err(format!("at most {MAX_ITEMS} items"))
            }
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "setup.progress")]
    Progress { progress: Progress },
    #[serde(rename = "setup.report")]
    Report { report: Report },
    #[serde(rename = "setup.scan")]
    Scan { scan: Scan },
    #[serde(rename = "setup.imported")]
    Imported { imported: Imported },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_and_replies_keep_their_dotted_names_through_the_wrappers() {
        let command = crate::Command::Setup(Command::ImportApply {
            sources: vec![Source::Claude],
            items: vec!["mcp:github".into()],
        });
        let text = serde_json::to_string(&command).unwrap();
        assert!(text.contains("\"setup.import_apply\""), "{text}");
        assert_eq!(serde_json::from_str::<crate::Command>(&text).unwrap(), command);
        let reply = crate::Reply::Setup(Reply::Progress {
            progress: Progress {
                step: Step::Tools,
                finished: false,
                facts: vec![Fact {
                    step: Step::Commander,
                    text: "stapler is the commander".into(),
                }],
                saved: Some(1),
                folder: Some("~/.ftll".into()),
            },
        });
        let text = serde_json::to_string(&reply).unwrap();
        assert_eq!(serde_json::from_str::<crate::Reply>(&text).unwrap(), reply);
        assert_eq!(Step::Welcome.previous(), Step::Welcome);
        assert_eq!(Step::Machines.next(), Step::Done);
        assert_eq!(Step::Done.next(), Step::Done);
    }
}
