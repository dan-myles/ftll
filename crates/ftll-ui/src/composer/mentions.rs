//! Local results for the @ menu. They stay above the files so a late search can't move
//! the keyboard selection. Only file picks become attachments.

use ftll_protocol::sidebar::Shelf;

use super::popovers::{FILE_RESULTS, Popover};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::Theme;

#[derive(Clone, Debug, PartialEq)]
pub enum Mention {
    Thread {
        id: ftll_protocol::ThreadId,
        title: String,
    },
    Project {
        name: String,
        path: String,
    },
    Model {
        id: String,
        name: String,
    },
}

/// The query is already lowercase. Bound the window scan for long pasted queries.
/// Unicode titles need whole-string lowercasing, including context-sensitive final sigma.
fn contains_folded(text: &str, query: &str) -> bool {
    if !text.is_ascii() || query.len() > 16 {
        return text.to_lowercase().contains(query);
    }
    let Some((&first, rest)) = query.as_bytes().split_first() else {
        return true;
    };
    text.as_bytes()
        .windows(query.len())
        .any(|window| window[0].to_ascii_lowercase() == first && window[1..].eq_ignore_ascii_case(rest))
}

impl Mention {
    pub fn label(&self, th: &Theme) -> (&str, String) {
        match self {
            Self::Thread { title, .. } => (title, th.tr("Thread").into()),
            Self::Project { name, path } => (name, format!("{} · {path}", th.tr("Project"))),
            Self::Model { name, id } => (name, format!("{} · {id}", th.tr("Model"))),
        }
    }

    pub fn key(&self) -> String {
        match self {
            Self::Thread { id, .. } => format!("mention-thread-{id}"),
            Self::Project { path, .. } => format!("mention-project-{path}"),
            Self::Model { id, .. } => format!("mention-model-{id}"),
        }
    }

    pub fn text(&self) -> String {
        match self {
            Self::Thread { id, .. } => format!(
                "{} (ftll_thread read, thread={id})",
                crate::organize::thread_link(id)
            ),
            Self::Project { path, .. } => format!("@{path:?}"),
            Self::Model { id, .. } => format!("model:{id}"),
        }
    }
}

/// Leave space for files even when the query also matches a whole model family.
pub fn matches(s: &State, query: &str) -> Vec<Mention> {
    let Some(current) = s.current_thread() else {
        return vec![];
    };
    if query.is_empty() {
        return vec![];
    }
    let query = query.to_lowercase();
    let shell = &s.store.shell;
    let mut threads = shell
        .threads_in(&current.project)
        .filter(|t| {
            t.id != current.id
                && t.sidebar.shelf != Shelf::Archived
                && !shell.by_agent(&t.id)
                && contains_folded(&t.title, &query)
        })
        .map(|t| Mention::Thread {
            id: t.id.clone(),
            title: t.title.clone(),
        });
    let mut projects = shell.projects.iter().filter_map(|p| {
        if p.sidebar.archived || p.sidebar.scratch {
            return None;
        }
        let path = match &current.machine {
            Some(machine) => &p.checkouts.iter().find(|c| &c.machine == machine)?.path,
            None => &p.path,
        };
        let folder = path.rsplit(['/', '\\']).next().unwrap_or(path);
        (contains_folded(&p.name, &query) || contains_folded(folder, &query)).then(|| Mention::Project {
            name: p.name.clone(),
            path: path.clone(),
        })
    });
    let words: Vec<_> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let enough = words.iter().flat_map(|w| w.chars()).nth(1).is_some();
    let available = if enough { s.picker_models() } else { Vec::new() };
    let mut models = available
        .into_iter()
        .filter(|m| {
            let names = format!("{} {} {}", m.id, m.name, m.provider_name).to_lowercase();
            words.iter().all(|word| {
                names
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|name| name.starts_with(word))
            })
        })
        .map(|m| Mention::Model {
            id: m.id,
            name: m.name,
        });
    let mut picks = Vec::new();
    for _ in 0..4 {
        let count = picks.len();
        picks.extend(threads.next());
        picks.extend(projects.next());
        picks.extend(models.next());
        if picks.len() == count || picks.len() >= 4 {
            break;
        }
    }
    picks.truncate(4);
    picks
}

impl State {
    pub(super) fn refresh_model_mentions(&mut self) {
        let Popover::Files { query, .. } = &self.composer.popover else {
            return;
        };
        let picks = matches(self, query);
        let Popover::Files {
            local,
            selected,
            results,
            ..
        } = &mut self.composer.popover
        else {
            return;
        };
        let file = selected.checked_sub(local.len()).filter(|&i| i < results.len());
        // Only fill free slots. A user navigating files must still accept the same file.
        let limit = 4.min(FILE_RESULTS as usize - results.len());
        for pick in picks {
            if local.len() >= limit {
                break;
            }
            if matches!(pick, Mention::Model { .. }) && !local.contains(&pick) {
                local.push(pick);
            }
        }
        if let Some(index) = file {
            *selected = local.len() + index;
        }
    }
}

#[test]
fn mention_search_preserves_lowercase_substrings() {
    for title in [
        "Publish README",
        "İstanbul",
        "ΟΣΟΣ",
        "Kelvin",
        "0123456789ABCDEFGHIJ",
    ] {
        for word in [
            "",
            "P",
            "readme",
            "MIss",
            "İS",
            "ΟΣ",
            "ΟΣΟ",
            "K",
            "123456789abcdefghij",
        ] {
            let query = word.to_lowercase();
            assert_eq!(
                contains_folded(title, &query),
                title.to_lowercase().contains(&query),
                "{title:?} with {query:?}"
            );
        }
    }
}
