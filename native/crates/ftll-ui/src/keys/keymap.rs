//! The keys in effect: every action's default keys, changed by the user's keybindings file.
//!
//! The file (`keybindings.json` in the app's data folder) is a list of rules, as T3 Code's and
//! VS Code's are:
//!
//! ```json
//! [
//!   { "key": "mod+shift+k", "command": "palette.toggle" },
//!   { "key": "mod+t", "command": "thread.new", "when": "!threadOpen" },
//!   { "command": "-thread.pin" }
//! ]
//! ```
//!
//! A rule adds a binding; a command with a leading `-` removes that command's default keys
//! (only `key`, when given). A later rule wins over an earlier one and over every default.

use crate::i18n::Translate;
use crate::theme::Language;
use rune::{Chord, KeyEvent, KeyPlatform};
use serde_json::{Map, Value};

use super::actions::Action;
use super::registry;
use super::when::{self, Context, When};

/// One line of the user's file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub key: Option<String>,
    pub command: String,
    pub when: Option<String>,
}

impl Rule {
    pub fn bind(key: &str, command: &str) -> Self {
        Rule {
            key: Some(key.to_owned()),
            command: command.to_owned(),
            when: None,
        }
    }

    pub fn unbind(command: &str) -> Self {
        Rule {
            key: None,
            command: format!("-{command}"),
            when: None,
        }
    }

    /// The action it names, with or without the `-`.
    pub fn target(&self) -> &str {
        self.command.strip_prefix('-').unwrap_or(&self.command)
    }
}

/// A key in effect.
#[derive(Debug, Clone)]
pub struct Binding {
    pub chord: Chord,
    /// The action's place in [`registry`].
    pub action: usize,
    /// The binding's own clause and its action's, together: when the key does something.
    pub when: Option<When>,
    /// From the user's file, not a default.
    pub user: bool,
}

/// Two bindings on the same keys whose clauses can hold at once: a press runs only the first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub chord: String,
    pub actions: (usize, usize),
}

#[derive(Debug, Clone, Default)]
pub struct Keymap {
    /// The user's rules, as read or as Settings last wrote them.
    pub rules: Vec<Rule>,
    /// Bindings in the order a press tries them: the user's, newest first, then the defaults.
    pub bindings: Vec<Binding>,
    pub conflicts: Vec<Conflict>,
    /// What in the user's file couldn't be used, said plainly.
    pub problems: Vec<Problem>,
    /// Counts rebuilds, so what caches labels knows to read them again.
    pub generation: u64,
}

/// Keep the user's binding and parser details intact when the language changes.
#[derive(Debug, Clone)]
pub enum Problem {
    Unknown(String),
    Invalid { command: String, detail: String },
    NoKey(String),
    Json(String),
    NotAList,
    NoCommand(usize),
}

impl Problem {
    pub fn message(&self, language: Language) -> String {
        match self {
            Self::Unknown(command) => localized!(
                language,
                "“{command}” is not an action.",
                "«{command}» no es una acción."
            ),
            Self::Invalid { command, detail } => localized!(
                language,
                "{detail} (for {command}).",
                "{detail} (para {command})."
            ),
            Self::NoKey(command) => localized!(
                language,
                "A rule for {command} has no key.",
                "Falta una tecla en una regla de {command}."
            ),
            Self::Json(error) => localized!(
                language,
                "The keybindings file isn't JSON: {error}.",
                "El archivo de atajos no contiene JSON válido: {error}."
            ),
            Self::NotAList => language
                .tr("The keybindings file should be a list of rules.")
                .into(),
            Self::NoCommand(n) => localized!(
                language,
                "Rule {n} has no command.",
                "La regla {n} no tiene comando."
            ),
        }
    }
}

fn both(a: Option<When>, b: Option<When>) -> Option<When> {
    match (a, b) {
        (Some(a), Some(b)) => Some(When::And(Box::new(a), Box::new(b))),
        (a, b) => a.or(b),
    }
}

fn action_when(a: &Action) -> Option<When> {
    a.when
        .map(|w| When::parse(w).unwrap_or_else(|e| panic!("action {}: {e}", a.id)))
}

impl Keymap {
    /// The defaults alone.
    pub fn defaults() -> Self {
        Self::with_rules(Vec::new(), Vec::new())
    }

    /// The defaults changed by the user's file `text`. A file that doesn't parse is left out
    /// whole, and says why.
    pub fn from_file(text: &str) -> Self {
        match parse(text) {
            Ok((rules, problems)) => Self::with_rules(rules, problems),
            Err(problem) => Self::with_rules(Vec::new(), vec![problem]),
        }
    }

    pub fn with_rules(rules: Vec<Rule>, mut problems: Vec<Problem>) -> Self {
        let actions = registry();
        let index = |id: &str| actions.iter().position(|a| a.id == id);
        let mut user = Vec::new();
        // Defaults a `-` rule took away: (action, chord or every chord).
        let mut removed: Vec<(usize, Option<Chord>)> = Vec::new();
        for rule in &rules {
            let Some(action) = index(rule.target()) else {
                problems.push(Problem::Unknown(rule.target().to_owned()));
                continue;
            };
            let chord = match rule.key.as_deref().map(Chord::parse) {
                Some(Ok(chord)) => Some(chord),
                Some(Err(error)) => {
                    problems.push(Problem::Invalid {
                        command: rule.target().to_owned(),
                        detail: error.to_string(),
                    });
                    continue;
                }
                None => None,
            };
            let clause = match rule.when.as_deref().map(When::parse) {
                Some(Ok(w)) => Some(w),
                Some(Err(error)) => {
                    problems.push(Problem::Invalid {
                        command: rule.target().to_owned(),
                        detail: error.to_string(),
                    });
                    continue;
                }
                None => None,
            };
            if rule.command.starts_with('-') {
                removed.push((action, chord));
                continue;
            }
            let Some(chord) = chord else {
                problems.push(Problem::NoKey(rule.target().to_owned()));
                continue;
            };
            user.push(Binding {
                chord,
                action,
                when: both(clause, action_when(actions[action])),
                user: true,
            });
        }
        user.reverse();
        let mut bindings = user;
        for (i, action) in actions.iter().enumerate() {
            for key in action.keys {
                let chord = Chord::parse(key).unwrap_or_else(|e| panic!("action {}: {e}", action.id));
                let gone = removed
                    .iter()
                    .any(|(a, c)| *a == i && c.as_ref().is_none_or(|c| same(c, &chord)));
                if !gone {
                    bindings.push(Binding {
                        chord,
                        action: i,
                        when: action_when(action),
                        user: false,
                    });
                }
            }
        }
        let mut conflicts = Vec::new();
        for (i, a) in bindings.iter().enumerate() {
            for b in &bindings[i + 1..] {
                if a.action != b.action
                    && same(&a.chord, &b.chord)
                    && when::overlap(a.when.as_ref(), b.when.as_ref())
                {
                    conflicts.push(Conflict {
                        chord: a.chord.to_string(),
                        actions: (a.action, b.action),
                    });
                }
            }
        }
        Keymap {
            rules,
            bindings,
            conflicts,
            problems,
            generation: 0,
        }
    }

    /// The action `key` runs now, if any: the first binding on those keys whose clause holds.
    pub fn resolve(&self, key: &KeyEvent, context: Context) -> Option<usize> {
        self.bindings
            .iter()
            .find(|b| b.chord.matches(key) && b.when.as_ref().is_none_or(|w| w.holds(context)))
            .map(|b| b.action)
    }

    /// The chords `action` has, first the one menus and hints show.
    pub fn chords(&self, action: usize) -> impl Iterator<Item = &Chord> {
        self.bindings
            .iter()
            .filter(move |b| b.action == action)
            .map(|b| &b.chord)
    }

    /// The other actions sharing a key with `action` where both can fire.
    pub fn conflicts_of(&self, action: usize) -> impl Iterator<Item = usize> + '_ {
        self.conflicts.iter().filter_map(move |c| match c.actions {
            (a, b) if a == action => Some(b),
            (a, b) if b == action => Some(a),
            _ => None,
        })
    }

    /// The rules with `action` bound to `chord` alone, in place of its defaults.
    pub fn rebound(&self, action: &str, chord: &Chord) -> Vec<Rule> {
        let mut rules = self.reset(action);
        rules.push(Rule::unbind(action));
        rules.push(Rule::bind(&chord.to_string(), action));
        rules
    }

    /// The rules with `action` no longer on `chord`: its rule for it dropped, or its default
    /// taken away.
    pub fn without(&self, action: &str, chord: &Chord) -> Vec<Rule> {
        let mut rules: Vec<Rule> = self
            .rules
            .iter()
            .filter(|r| {
                !(r.command == action
                    && r.key
                        .as_deref()
                        .and_then(|k| Chord::parse(k).ok())
                        .is_some_and(|k| same(&k, chord)))
            })
            .cloned()
            .collect();
        let default = find_action(action).is_some_and(|a| {
            a.keys
                .iter()
                .any(|k| Chord::parse(k).is_ok_and(|k| same(&k, chord)))
        });
        if default {
            rules.push(Rule {
                key: Some(chord.to_string()),
                command: format!("-{action}"),
                when: None,
            });
        }
        rules
    }

    /// The rules without any for `action`: its defaults again.
    pub fn reset(&self, action: &str) -> Vec<Rule> {
        self.rules
            .iter()
            .filter(|r| r.target() != action)
            .cloned()
            .collect()
    }
}

fn find_action(id: &str) -> Option<&'static Action> {
    registry().iter().copied().find(|a| a.id == id)
}

fn same(a: &Chord, b: &Chord) -> bool {
    a.same_keys(b, KeyPlatform::current())
}

/// The user's file: rules, and what in it couldn't be read. Errs when it isn't a list at all.
pub fn parse(text: &str) -> Result<(Vec<Rule>, Vec<Problem>), Problem> {
    if text.trim().is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let value: Value = serde_json::from_str(text).map_err(|e| Problem::Json(e.to_string()))?;
    let Value::Array(items) = value else {
        return Err(Problem::NotAList);
    };
    let mut rules = Vec::new();
    let mut problems = Vec::new();
    for (n, item) in items.iter().enumerate() {
        let text = |name: &str| item.get(name).and_then(Value::as_str).map(str::to_owned);
        match text("command") {
            Some(command) => rules.push(Rule {
                key: text("key"),
                command,
                when: text("when"),
            }),
            None => problems.push(Problem::NoCommand(n + 1)),
        }
    }
    Ok((rules, problems))
}

/// `rules` as the file holds them.
pub fn write(rules: &[Rule]) -> String {
    let list = rules
        .iter()
        .map(|r| {
            let mut m = Map::new();
            if let Some(key) = &r.key {
                m.insert("key".into(), Value::String(key.clone()));
            }
            m.insert("command".into(), Value::String(r.command.clone()));
            if let Some(when) = &r.when {
                m.insert("when".into(), Value::String(when.clone()));
            }
            Value::Object(m)
        })
        .collect();
    serde_json::to_string_pretty(&Value::Array(list)).unwrap_or_else(|_| "[]".into()) + "\n"
}
