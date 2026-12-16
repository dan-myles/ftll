//! What a person needs to make a choice. The queue's answer protocol stays
//! authoritative. A card can explain a choice, never change its meaning.

use serde::{Deserialize, Serialize};

use crate::ThreadId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    #[serde(default)]
    pub question: String,
    pub context: String,
    pub links: Vec<Evidence>,
    pub options: Vec<OptionChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommendation: Option<String>,
    pub why_human: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionChange {
    pub label: String,
    pub consequence: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagram: Option<Diagram>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Diagram {
    Mermaid { source: String },
    Chart { title: String, spec: serde_json::Value },
}

/// A number belongs in the label of the source that establishes it. Source
/// means the originating thread, resolved from the link by the commander.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Evidence {
    Source { label: String },
    Thread { label: String, thread: ThreadId },
    Web { label: String, url: String },
}

impl Evidence {
    pub fn label(&self) -> &str {
        match self {
            Self::Source { label } | Self::Thread { label, .. } | Self::Web { label, .. } => label,
        }
    }
}

impl Decision {
    /// An existing title is the question for a notice or ask_user. For an
    /// outward command the author supplies it. Labels must match in order.
    pub fn check(&mut self, title: Option<&str>, labels: &[String]) -> Result<(), String> {
        if let Some(title) = title {
            if !self.question.is_empty() && self.question != title {
                return Err("Use the same question in the decision and its title.".into());
            }
            self.question = title.into();
        }
        let words = |text: &str| !text.trim().is_empty() && text.len() <= 1024;
        if !words(&self.question)
            || !words(&self.context)
            || !words(&self.why_human)
            || self.recommendation.as_deref().is_some_and(|r| !words(r))
        {
            return Err("Fill in question, context and why_human. Each field takes 1 to 1024 bytes.".into());
        }
        if self.options.len() != labels.len()
            || self
                .options
                .iter()
                .zip(labels)
                .any(|(o, label)| &o.label != label || !words(&o.consequence))
        {
            return Err(format!(
                "Give a consequence for each option in order, with these exact labels: {labels:?}."
            ));
        }
        if !(1..=8).contains(&self.links.len())
            || self.links.iter().any(|link| {
                !words(link.label())
                    || link.label().len() > 160
                    || match link {
                        Evidence::Source { .. } => false,
                        Evidence::Thread { thread, .. } => !words(thread.as_str()),
                        Evidence::Web { url, .. } => {
                            !url.starts_with("https://")
                                || url.len() <= 8
                                || url.chars().any(|c| c.is_whitespace() || c.is_control())
                        }
                    }
            })
        {
            return Err("Link the supporting threads, PRs, issues or measurements in links. Give 1 to 8 labelled sources. Web links must use HTTPS.".into());
        }
        if serde_json::to_vec(self).map_or(true, |json| json.len() > 8192) {
            return Err("Shorten the decision to 8192 bytes, including diagrams.".into());
        }
        Ok(())
    }
}
