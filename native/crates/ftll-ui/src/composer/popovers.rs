//! What opens above the field as you type: `/` lists commands (FTLL's and the backend's), `@`
//! finds threads, projects, models and workspace files, `$` lists the backend's skills (U6).

use crate::i18n::Translate;
use ftll_design::theme::brand;
use ftll_protocol::{FileMatch, RequestId, SlashCommand};
use rune::{Align, El, Key, KeyEvent, Side, col};

use super::Composer;
use crate::app::State;
use crate::theme::{Theme, glass, icon, motion, space, text};

/// How many files the `@` popover shows.
pub const FILE_RESULTS: u32 = 8;

/// The `/command` or `@query` the caret is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    /// The draft is `/query`, the caret in its first word.
    Slash(String),
    Pull {
        start: usize,
        query: String,
    },
    /// `@query` ends at the caret; `start` is the byte of the `@`.
    Mention {
        start: usize,
        query: String,
    },
    // `$` skills (U6)
    /// `$query` ends at the caret; `start` is the byte of the `$`.
    Skill {
        start: usize,
        query: String,
    },
}

/// The `/` or `@` token at `caret` (a byte offset), if any.
pub fn token(text: &str, caret: usize) -> Option<Token> {
    let before = text.get(..caret)?;
    if let Some(query) = before.strip_prefix('/')
        && !query.contains(char::is_whitespace)
    {
        return Some(Token::Slash(query.to_owned()));
    }
    let start = before.trim_end_matches(|c: char| !c.is_whitespace()).len();
    let word = &before[start..];
    if let Some(query) = word.strip_prefix('#')
        && query
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '/'))
    {
        return Some(Token::Pull {
            start,
            query: query.to_owned(),
        });
    }
    // `$` skills (U6)
    if let Some(query) = word.strip_prefix('$') {
        return Some(Token::Skill {
            start,
            query: query.to_owned(),
        });
    }
    let query = word.strip_prefix('@')?;
    Some(Token::Mention {
        start,
        query: query.to_owned(),
    })
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Popover {
    #[default]
    Closed,
    Pulls(super::references::References),
    Slash {
        query: String,
        selected: usize,
    },
    Files {
        start: usize,
        query: String,
        selected: usize,
        local: Vec<super::mentions::Mention>,
        results: Vec<FileMatch>,
        /// The newest search; replies to older ones are dropped.
        asked: Option<RequestId>,
    },
    // `$` skills (U6)
    Skills {
        start: usize,
        query: String,
        selected: usize,
    },
}

impl Popover {
    /// Replacing the open menu's results is a beat. Each new search supersedes
    /// the last one, and an unrelated reply mustn't animate the editor.
    pub(crate) fn expects_results(&self, request: &RequestId) -> bool {
        match self {
            Self::Pulls(refs) => refs.request.as_ref() == Some(request),
            Self::Files { asked, .. } => asked.as_ref() == Some(request),
            _ => false,
        }
    }

    /// Follows the token under the caret. Returns a query to search files for when it changed.
    pub fn update(&mut self, token: Option<Token>) -> Option<String> {
        match token {
            None | Some(Token::Pull { .. }) => {
                *self = Popover::Closed;
                None
            }
            Some(Token::Slash(query)) => {
                *self = Popover::Slash { query, selected: 0 };
                None
            }
            Some(Token::Skill { start, query }) => {
                *self = Popover::Skills {
                    start,
                    query,
                    selected: 0,
                };
                None
            }
            Some(Token::Mention { start, query }) => {
                if let Popover::Files {
                    start: open,
                    query: current,
                    ..
                } = self
                    && *open == start
                    && *current == query
                {
                    return None;
                }
                *self = Popover::Files {
                    start,
                    query: query.clone(),
                    selected: 0,
                    local: Vec::new(),
                    results: Vec::new(),
                    asked: None,
                };
                Some(query)
            }
        }
    }

    pub fn asked(&mut self, id: RequestId) {
        if let Popover::Files { asked, .. } = self {
            *asked = Some(id);
        }
    }

    /// Search results, kept only when they answer the newest search.
    pub fn found(&mut self, request: &RequestId, files: Vec<FileMatch>) {
        if let Popover::Files {
            asked,
            results,
            local,
            ..
        } = self
            && asked.as_ref() == Some(request)
        {
            *asked = None;
            *results = files
                .into_iter()
                .take(FILE_RESULTS as usize - local.len())
                .collect();
        }
    }
}

/// A command from the `/` menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slash {
    Model,
    Compact,
    Clear,
    Side(String),
    Backend { name: String, arguments: String },
}

/// FTLL's own commands: name, what it does.
pub const BUILT_IN: &[(&str, &str)] = &[
    ("model", "Pick the model for this thread"),
    ("compact", "Summarize the conversation to free the context window"),
    ("clear", "Start a fresh session in this thread"),
    ("side", "Ask a question in a separate fork"),
    ("btw", "Open a side chat, like /side"),
];

/// Reads a typed command: `/compact`, or a backend's `/review main`.
pub fn parse_slash(text: &str, backend: &[SlashCommand]) -> Option<Slash> {
    let rest = text.strip_prefix('/')?;
    let (name, arguments) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    match name {
        "model" => Some(Slash::Model),
        "compact" => Some(Slash::Compact),
        "clear" => Some(Slash::Clear),
        "side" | "btw" => Some(Slash::Side(arguments.trim().to_owned())),
        _ if backend.iter().any(|c| c.name == name && c.skill.is_none()) => Some(Slash::Backend {
            name: name.to_owned(),
            arguments: arguments.trim().to_owned(),
        }),
        _ => None,
    }
}

/// An entry in the `/` menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlashEntry {
    pub name: String,
    pub description: String,
    pub built_in: bool,
}

/// Commands whose names start with `query`, FTLL's first.
pub fn slash_entries(query: &str, backend: &[SlashCommand]) -> Vec<SlashEntry> {
    let query = query.to_lowercase();
    let built_in = BUILT_IN.iter().map(|(name, description)| SlashEntry {
        name: (*name).to_owned(),
        description: (*description).to_owned(),
        built_in: true,
    });
    // `$` skills (U6): skills are the `$` menu's.
    let theirs = backend
        .iter()
        .filter(|c| c.skill.is_none() && !BUILT_IN.iter().any(|(name, _)| *name == c.name))
        .map(|c| SlashEntry {
            name: c.name.clone(),
            description: c.description.clone().unwrap_or_default(),
            built_in: false,
        });
    built_in
        .chain(theirs)
        .filter(|e| e.name.to_lowercase().starts_with(&query))
        .collect()
}

// `$` skills (U6)
/// Skills whose names contain `query`, those starting with it first.
pub fn skill_entries<'a>(query: &str, backend: &'a [SlashCommand]) -> Vec<&'a SlashCommand> {
    let query = query.to_lowercase();
    let mut found: Vec<&SlashCommand> = backend
        .iter()
        .filter(|c| c.skill.is_some() && c.name.to_lowercase().contains(&query))
        .collect();
    found.sort_by_key(|c| !c.name.to_lowercase().starts_with(&query));
    found
}

/// The skills `text` names as `$name` words, as attachments the agent loads with it.
pub fn named_skills(text: &str, backend: &[SlashCommand]) -> Vec<ftll_protocol::Attachment> {
    let words: std::collections::HashSet<&str> = text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '.' | ';' | ':' | '!' | '?' | ')' | '('))
        .filter_map(|w| w.strip_prefix('$'))
        .collect();
    backend
        .iter()
        .filter_map(|c| {
            let id = c.skill.as_ref()?;
            words
                .contains(c.name.as_str())
                .then(|| ftll_protocol::Attachment::Skill {
                    id: id.clone(),
                    name: c.name.clone(),
                })
        })
        .collect()
}

impl State {
    pub(crate) fn composer_commands(&self) -> &[SlashCommand] {
        self.current_project()
            .and_then(|p| self.composer.commands.get(&p))
            .map_or(&[], Vec::as_slice)
    }

    fn slash_menu(&self) -> Vec<SlashEntry> {
        match &self.composer.popover {
            Popover::Slash { query, .. } => {
                let mut entries = slash_entries(query, self.composer_commands());
                if !self.can_side_chat() {
                    entries.retain(|e| !matches!(e.name.as_str(), "side" | "btw"));
                }
                entries
            }
            _ => Vec::new(),
        }
    }

    /// Picks the popover's row `at`.
    pub fn accept_popover(&mut self, at: usize) {
        match self.composer.popover.clone() {
            Popover::Slash { .. } => {
                let Some(entry) = self.slash_menu().get(at).cloned() else {
                    return;
                };
                // N2: Return on a fully typed goal reads its status. A partial name
                // completes to a draft, like the other backend commands.
                if entry.name == "goal" && self.composer.draft.text == "/goal" {
                    self.submit(false);
                } else if entry.built_in {
                    if let Some(slash) = parse_slash(&format!("/{}", entry.name), &[]) {
                        self.run_slash(slash);
                    }
                } else {
                    self.composer.set_draft(format!("/{} ", entry.name));
                    self.composer.popover = Popover::Closed;
                }
            }
            Popover::Pulls(refs) => self.insert_pull(&refs, at),
            Popover::Files {
                start,
                query,
                local,
                results,
                ..
            } => {
                let (_, caret) = self.composer.draft.range();
                let draft = &mut self.composer.draft;
                if token(&draft.text, caret) != Some(Token::Mention { start, query }) {
                    return;
                }
                let text = if let Some(pick) = local.get(at) {
                    pick.text()
                } else if let Some(file) = results.get(at - local.len()) {
                    self.composer.mentions.push(file.path.clone());
                    format!("@{}", file.path)
                } else {
                    return;
                };
                draft.set_selection(start, caret);
                draft.insert(&format!("{text} "));
                self.composer.popover = Popover::Closed;
            }
            // `$` skills (U6): the word becomes `$name`.
            Popover::Skills { start, query, .. } => {
                let Some(name) = skill_entries(&query, self.composer_commands())
                    .get(at)
                    .map(|c| c.name.clone())
                else {
                    return;
                };
                let (_, caret) = self.composer.draft.range();
                let draft = &mut self.composer.draft;
                draft.set_selection(start, caret);
                draft.insert(&format!("${name} "));
                self.composer.popover = Popover::Closed;
            }
            Popover::Closed => {}
        }
    }
}

fn rows(composer: &Composer, s: &State) -> usize {
    match &composer.popover {
        Popover::Slash { .. } => s.slash_menu().len(),
        Popover::Pulls(refs) => refs.shown.len() + usize::from(refs.can_browse()),
        Popover::Files { local, results, .. } => local.len() + results.len(),
        Popover::Skills { query, .. } => skill_entries(query, s.composer_commands()).len(),
        Popover::Closed => 0,
    }
}

/// Up, Down, Return, Tab and Escape while a popover is open.
pub fn key(s: &mut State, key: &KeyEvent) -> bool {
    if s.composer.popover == Popover::Closed || key.mods.shift || key.mods.cmd {
        return false;
    }
    let count = rows(&s.composer, s);
    let selected = match &mut s.composer.popover {
        Popover::Pulls(refs) => &mut refs.selected,
        Popover::Slash { selected, .. }
        | Popover::Files { selected, .. }
        | Popover::Skills { selected, .. } => selected,
        Popover::Closed => return false,
    };
    match key.key {
        Key::Down if count > 0 => {
            *selected = (*selected + 1) % count;
            true
        }
        Key::Up if count > 0 => {
            *selected = (*selected + count - 1) % count;
            true
        }
        Key::Enter | Key::Tab if count > 0 => {
            let at = *selected;
            s.accept_popover(at);
            true
        }
        Key::Escape => {
            s.composer.popover = Popover::Closed;
            true
        }
        _ => false,
    }
}

/// Arrow keys move these menus while the editor keeps focus. The slash list
/// handles its own reveal through Rune's virtual stack.
pub(super) fn selected_key(s: &State) -> Option<String> {
    match &s.composer.popover {
        Popover::Pulls(refs) => refs
            .shown
            .get(refs.selected)
            .map(|i| format!("reference-{}", refs.recent[*i].number))
            .or_else(|| refs.can_browse().then(|| "reference-history".to_owned())),
        Popover::Files {
            local,
            results,
            selected,
            ..
        } => local.get(*selected).map(|pick| pick.key()).or_else(|| {
            results
                .get(selected.checked_sub(local.len())?)
                .map(|f| format!("mention-file-{}", f.path))
        }),
        Popover::Skills { selected, query, .. } => skill_entries(query, s.composer_commands())
            .get(*selected)
            .map(|skill| format!("skill-{}", skill.name)),
        Popover::Closed | Popover::Slash { .. } => None,
    }
}

fn entry_row(
    th: &Theme,
    key: String,
    selected: bool,
    title: String,
    detail: Option<String>,
    at: usize,
    glyph: Option<&'static rune::Icon>,
) -> El {
    // Only the highlight fades. The rows follow the panel as one when results arrive.
    let highlight = rune::el()
        .pin(Some(0.), Some(0.), Some(0.), Some(0.))
        .radius(brand::RADIUS_CARD)
        .fill(brand::palette(th).input)
        .motion(motion::HAND)
        .opacity(if selected { 1. } else { 0. });
    rune::row()
        .key(key)
        .role("option")
        .focus_selected(selected)
        .w_full()
        .py(10.)
        .px(space::X3)
        .gap(space::X3)
        .center_y()
        .radius(brand::RADIUS_CARD)
        .hover_fill(th.hover)
        .on_press(move |s: &mut State| s.accept_popover(at))
        .child(highlight)
        .children(
            glyph.map(|icon| rune::icon(icon, icon::QUERY).color(if selected { th.ink } else { th.ink3 })),
        )
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(1.)
                .child(text::clipped(th, title, brand::geist(15., 480., 23.)).color(th.ink))
                .children(detail.map(|d| text::clipped(th, d, text::TURN_DETAIL).color(th.ink3))),
        )
}

pub(super) fn group(th: &Theme, label: &str) -> El {
    text::clipped(th, label.to_owned(), brand::geist(12., 540., 18.))
        .color(th.ink3)
        .w_full()
        .pt(space::X3)
        .pb(6.)
        .px(10.)
}

/// The open popover, above the composer.
pub fn view(s: &State, th: &Theme) -> Option<El> {
    let mut list = col().w_full();
    if matches!(&s.composer.popover, Popover::Pulls(_) | Popover::Files { .. }) {
        // Inherit the menu's own spring so the lower edge never passes the composer.
        list = list.key("reference-list").clip_soft(space::X1);
    }
    match &s.composer.popover {
        Popover::Closed => return None,
        Popover::Pulls(refs) => {
            if refs.shown.is_empty() {
                let hint = if refs.request.is_some() {
                    th.tr("Loading pull requests…")
                } else if refs.failed {
                    th.tr("Couldn’t load pull requests")
                } else {
                    th.tr("No matching recent pull requests")
                };
                list = list.child(motion::screen(
                    text::line(th, hint, text::UI)
                        .key(hint)
                        .color(th.ink3)
                        .padding(space::X2),
                ));
            }
            let mut previous = None;
            for (at, &index) in refs.shown.iter().enumerate() {
                use ftll_protocol::git::PrState;
                let pr = &refs.recent[index];
                let state = match pr.state {
                    PrState::Merged => th.tr("Merged"),
                    PrState::Closed => th.tr("Closed"),
                    PrState::Open => th.tr("Open"),
                    PrState::Draft => th.tr("Draft"),
                };
                if refs.history && previous != Some(pr.state) {
                    list = list.child(group(th, state));
                }
                previous = Some(pr.state);
                let detail = if refs.history {
                    pr.updated
                        .and_then(|at| jiff::Timestamp::from_millisecond(at).ok())
                        .map(|at| {
                            at.to_zoned(jiff::tz::TimeZone::system())
                                .strftime("%b %-d")
                                .to_string()
                        })
                } else {
                    Some(
                        pr.author
                            .as_ref()
                            .map_or_else(|| state.to_owned(), |a| format!("{state} · {a}")),
                    )
                };
                list = list.child(motion::screen(entry_row(
                    th,
                    format!("reference-{}", pr.number),
                    at == refs.selected,
                    format!("#{} {}", pr.number, pr.title),
                    detail,
                    at,
                    Some(&icon::GIT_PULL_REQUEST),
                )));
            }
            if refs.can_browse() {
                let at = refs.shown.len();
                list = list.child(entry_row(
                    th,
                    "reference-history".into(),
                    at == refs.selected,
                    localized!(th, "Past pull requests", "Solicitudes anteriores"),
                    None,
                    at,
                    None,
                ));
            }
        }
        Popover::Slash { selected, .. } => {
            let entries = s.slash_menu();
            if entries.is_empty() {
                return None;
            }
            let mut options = col()
                .w_full()
                .growth(rune::GrowthSpec::default())
                .virtualize(64.)
                .reveal_selected(true);
            for (at, entry) in entries.iter().enumerate() {
                let detail = if entry.built_in {
                    BUILT_IN
                        .iter()
                        .find(|(name, _)| *name == entry.name)
                        .map(|(_, description)| th.tr(description))
                        .unwrap_or_default()
                } else {
                    entry.description.as_str()
                };
                options = options.child(entry_row(
                    th,
                    format!("slash-{}", entry.name),
                    at == *selected,
                    format!("/{}", entry.name),
                    Some(detail.to_owned()),
                    at,
                    None,
                ));
            }
            list = list
                .key("slash-list")
                .scroll(Default::default())
                .h(64. * entries.len().min(5) as f32)
                .child(options);
        }
        // `$` skills (U6)
        Popover::Skills { query, selected, .. } => {
            let skills = skill_entries(query, s.composer_commands());
            if skills.is_empty() {
                let hint = if s.composer_commands().iter().any(|c| c.skill.is_some()) {
                    localized!(
                        th,
                        "No skills match {query:?}",
                        "No hay habilidades para {query:?}"
                    )
                } else {
                    th.tr("This project has no skills").to_owned()
                };
                list = list.child(
                    text::line(th, hint, text::UI)
                        .key("skills-empty")
                        .color(th.ink3)
                        .padding(space::X2),
                );
            }
            for (at, skill) in skills.iter().enumerate() {
                let title = format!("${}", skill.name);
                list = list.child(entry_row(
                    th,
                    format!("skill-{}", skill.name),
                    at == *selected,
                    title,
                    skill.description.clone(),
                    at,
                    None,
                ));
            }
        }
        Popover::Files {
            local,
            results,
            selected,
            query,
            asked,
            ..
        } => {
            if local.is_empty() && results.is_empty() {
                let (key, hint) = if query.is_empty() {
                    ("mention-empty", th.tr("Type to search the workspace").to_owned())
                } else if asked.is_some() {
                    ("mention-searching", th.tr("Searching files…").to_owned())
                } else {
                    (
                        "mention-empty",
                        localized!(
                            th,
                            "No matches for {query:?}",
                            "No hay coincidencias para {query:?}"
                        ),
                    )
                };
                list = list.child(motion::screen(
                    text::line(th, hint, text::UI)
                        .key(key)
                        .color(th.ink3)
                        .padding(space::X2),
                ));
            }
            // Grow the local block up from the files. Both blocks inherit the
            // panel spring, so a row's hover spring can't move it through a neighbour.
            let mut picks = col()
                .key("mention-picks")
                .w_full()
                .gap(space::X1)
                .clip_soft(space::X1);
            if !local.is_empty() && !results.is_empty() {
                picks = picks.child(group(
                    th,
                    &localized!(th, "Threads and projects", "Hilos y proyectos"),
                ));
            }
            for (at, pick) in local.iter().enumerate() {
                let (name, detail) = pick.label(th);
                let title = name.to_owned();
                picks = picks.child(motion::screen(entry_row(
                    th,
                    pick.key(),
                    at == *selected,
                    title,
                    Some(detail),
                    at,
                    match pick {
                        super::mentions::Mention::Thread { .. } => Some(&icon::GIT_BRANCH),
                        super::mentions::Mention::Project { .. } => Some(&icon::FOLDER),
                        super::mentions::Mention::Model { .. } => None,
                    },
                )));
            }
            // Add both headings to the growing block. Files already on screen
            // stay at the same distance from the bottom of the menu.
            if !local.is_empty() && !results.is_empty() {
                picks = picks.child(group(th, th.tr("Files")));
            }
            let mut files = col().key("mention-files").w_full().gap(space::X1);
            for (index, found) in results.iter().enumerate() {
                let at = index + local.len();

                let name = found.path.rsplit('/').next().unwrap_or_default();
                let name = if found.directory {
                    format!("{name}/")
                } else {
                    name.to_owned()
                };
                files = files.child(motion::screen(entry_row(
                    th,
                    format!("mention-file-{}", found.path),
                    at == *selected,
                    name,
                    Some(found.path.clone()),
                    at,
                    Some(if found.directory {
                        &icon::FOLDER
                    } else {
                        &icon::FILE_TEXT
                    }),
                )));
            }
            if !local.is_empty() || !results.is_empty() {
                let gap = if local.is_empty() || results.is_empty() {
                    0.
                } else {
                    space::X1
                };
                list = list.gap(gap).child(picks).child(files);
            }
        }
    }
    let panel = glass::submenu(
        th,
        col()
            .key("composer-popover")
            .w(440.)
            .padding(space::X3)
            .anchored_fit("composer", Side::Top, Align::Start, space::X2),
    )
    .child(
        col()
            .w_full()
            // Size both groups before Rune fits the menu to the available space.
            // A fixed five-row cap can leave just the Files heading in view.
            .max_h(if matches!(s.composer.popover, Popover::Files { .. }) {
                640.
            } else {
                360.
            })
            .min_h(0.)
            .shrink()
            .scroll(Default::default())
            .child(list),
    );
    Some(crate::widgets::above_composer(th, panel))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caret_finds_slash_and_mention_tokens() {
        assert_eq!(token("/com", 4), Some(Token::Slash("com".into())));
        assert_eq!(token("/review main", 12), None, "arguments close the menu");
        assert_eq!(
            token("look at @src/ma", 15),
            Some(Token::Mention {
                start: 8,
                query: "src/ma".into()
            })
        );
        assert_eq!(
            token("mail me@host", 12),
            None,
            "an @ inside a word isn't a mention"
        );
        assert_eq!(
            token("@", 1),
            Some(Token::Mention {
                start: 0,
                query: String::new()
            })
        );
    }

    #[test]
    fn a_new_query_asks_again_and_old_replies_are_dropped() {
        let mut popover = Popover::Closed;
        let token = |q: &str| {
            Some(Token::Mention {
                start: 0,
                query: q.into(),
            })
        };
        assert_eq!(popover.update(token("ma")), Some("ma".into()));
        popover.asked("r1".into());
        assert_eq!(
            popover.update(token("ma")),
            None,
            "the same query doesn't search twice"
        );
        assert_eq!(popover.update(token("mai")), Some("mai".into()));
        popover.asked("r2".into());
        let file = |p: &str| FileMatch {
            path: p.into(),
            directory: false,
            positions: Vec::new(),
        };
        popover.found(&"r1".into(), vec![file("stale.rs")]);
        popover.found(&"r2".into(), vec![file("main.rs")]);
        assert!(matches!(&popover, Popover::Files { results, .. } if results[0].path == "main.rs"));
    }

    #[test]
    fn typed_commands_parse_and_the_menu_filters_by_prefix() {
        let backend = [SlashCommand {
            name: "review".into(),
            description: Some("review changes".into()),
            skill: None,
        }];
        assert_eq!(parse_slash("/compact", &backend), Some(Slash::Compact));
        assert_eq!(
            parse_slash("/review main", &backend),
            Some(Slash::Backend {
                name: "review".into(),
                arguments: "main".into()
            })
        );
        assert_eq!(parse_slash("/unknown", &backend), None);
        assert_eq!(parse_slash("not a command", &backend), None);
        let names: Vec<String> = slash_entries("c", &backend).into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["compact", "clear"]);
        assert_eq!(slash_entries("", &backend).len(), BUILT_IN.len() + 1);
    }
}
