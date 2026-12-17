use crate::app::State;
use crate::i18n::Translate;
use ftll_protocol::captain::{Captain, CaptainId};
use rune::TextEdit;

pub(super) struct Search {
    pub captain: Option<CaptainId>,
    pub query: String,
}

fn name(c: &Captain) -> String {
    c.name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase()
}

fn terms(text: &str) -> (Vec<&str>, String) {
    let mut quoted = false;
    let mut swarms = Vec::new();
    let mut query = String::new();
    for word in text.split_inclusive(char::is_whitespace) {
        if !quoted && let Some(value) = word.trim_end().strip_prefix("swarm:") {
            swarms.push(value);
        } else {
            let mut escaped = false;
            for c in word.chars() {
                if c == '"' && !escaped {
                    quoted = !quoted;
                }
                escaped = c == '\\' && !escaped;
            }
            query.push_str(word);
        }
    }
    (swarms, query.trim().to_owned())
}

impl State {
    fn resolve_swarm(&self, value: &str) -> Option<&CaptainId> {
        let slug = value.to_lowercase();
        let mut matches = super::view::filter_swarms(self)?.filter(|c| {
            if let Some(id) = value.strip_prefix('#') {
                c.id.as_str() == id
            } else {
                name(c) == slug
            }
        });
        let first = matches.next()?;
        matches.next().is_none().then_some(&first.id)
    }

    pub(super) fn pull_search(&self) -> Result<Search, &'static str> {
        let text = self.pulls.query.text.trim();
        if !self.github_pulls() {
            return Ok(Search {
                captain: self.pulls.captain.clone(),
                query: text.into(),
            });
        }
        let (tokens, query) = terms(text);
        let captain = match tokens.as_slice() {
            [] => None,
            [value] => Some(
                self.resolve_swarm(value)
                    .ok_or_else(|| self.tr("Choose a matching swarm in this project."))?
                    .clone(),
            ),
            _ => return Err(self.tr("Choose one swarm at a time.")),
        };
        Ok(Search { captain, query })
    }

    pub(super) fn pull_query_text(&self, captain: Option<&CaptainId>, query: &str) -> TextEdit {
        let Some(id) = captain.filter(|_| self.github_pulls()) else {
            return TextEdit::new(query);
        };
        let slug = self
            .captain(id)
            .map(name)
            .filter(|slug| self.resolve_swarm(slug) == Some(id))
            .unwrap_or_else(|| format!("#{}", id.as_str()));
        TextEdit::new(format!("swarm:{slug} {query}").trim_end())
    }

    pub(super) fn search_pulls(&mut self) {
        if self.github_pulls() && !self.pulls.split {
            self.pulls.views.open = false;
            self.pulls.views.sorting = false;
        }
        self.pulls.views.applied = false;
        self.pulls.rows.clear();
        self.pulls.listed = false;
        self.pulls_list();
    }

    pub fn pulls_swarm(&mut self, captain: Option<CaptainId>) {
        self.pulls.choose_swarm = false;
        if self.github_pulls() {
            let (_, query) = terms(&self.pulls.query.text);
            self.pulls.query = self.pull_query_text(captain.as_ref(), &query);
        } else if captain == self.pulls.captain {
            return;
        }
        self.pulls.captain = captain;
        self.search_pulls();
    }
}
