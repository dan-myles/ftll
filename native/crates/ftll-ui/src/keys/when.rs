//! `when` clauses: when an action applies and when a key binding fires, as VS Code and T3 Code
//! write them. `threadOpen && !threadRunning`, `sidebarOpen || paletteOpen`, with parentheses.
//! The names are [`Flag`]s, each a fact about the UI state ([`Context::of`]).

use crate::app::State;

/// One fact a clause can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    /// A thread is open in the main column.
    ThreadOpen,
    /// The open thread runs.
    ThreadRunning,
    /// The open thread waits on you: an approval or an answer.
    ThreadWaiting,
    SidebarOpen,
    ArchivedOpen,
    PaletteOpen,
    SettingsOpen,
    MachinesOpen,
    /// The app is connected to its commander.
    Connected,
    /// The commander has sent this window its first shell snapshot.
    ShellReady,
    /// The app runs on macOS.
    IsMac,
    // Hub core
    /// A swarm's page shows.
    SwarmOpen,
    /// The project in question (a menu's, the open swarm's, the open thread's) has its swarm on.
    SwarmOn,
    /// Its swarm is paused or stopped and waits for you to resume it.
    SwarmPaused,
    /// It has no swarm on, and the app talks to a commander that could start one.
    SwarmStartable,
    // Batches (H10)
    /// Some swarm (a project's, or a named one) could take a batch.
    BatchStartable,
    // Self-update (U6)
    /// The commander runs another build than this app's.
    AppUpdatable,
}

impl Flag {
    pub const ALL: [Flag; 17] = [
        Flag::ThreadOpen,
        Flag::ThreadRunning,
        Flag::ThreadWaiting,
        Flag::SidebarOpen,
        Flag::ArchivedOpen,
        Flag::PaletteOpen,
        Flag::SettingsOpen,
        Flag::MachinesOpen,
        Flag::Connected,
        Flag::ShellReady,
        Flag::IsMac,
        Flag::SwarmOpen,
        Flag::SwarmOn,
        Flag::SwarmPaused,
        Flag::SwarmStartable,
        // Batches (H10)
        Flag::BatchStartable,
        // Self-update (U6)
        Flag::AppUpdatable,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Flag::ThreadOpen => "threadOpen",
            Flag::ThreadRunning => "threadRunning",
            Flag::ThreadWaiting => "threadWaiting",
            Flag::ArchivedOpen => "archivedOpen",
            Flag::SidebarOpen => "sidebarOpen",
            Flag::PaletteOpen => "paletteOpen",
            Flag::SettingsOpen => "settingsOpen",
            Flag::MachinesOpen => "machinesOpen",
            Flag::Connected => "connected",
            Flag::ShellReady => "shellReady",
            Flag::IsMac => "isMac",
            Flag::SwarmOpen => "swarmOpen",
            Flag::SwarmOn => "swarmOn",
            Flag::SwarmPaused => "swarmPaused",
            Flag::SwarmStartable => "swarmStartable",
            // Batches (H10)
            Flag::BatchStartable => "batchStartable",
            // Self-update (U6)
            Flag::AppUpdatable => "appUpdatable",
        }
    }

    fn named(name: &str) -> Option<Flag> {
        Flag::ALL.into_iter().find(|f| f.name() == name)
    }

    fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// Which flags hold right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Context(u32);

impl Context {
    pub fn of(s: &State) -> Self {
        let open = s.selected.as_ref().filter(|_| !s.machines.open);
        let status = open.and_then(|id| s.store.shell.thread(id)).map(|t| t.status);
        let mut c = Context::default();
        let mut set = |flag: Flag, on: bool| {
            if on {
                c.0 |= flag.bit();
            }
        };
        set(Flag::ThreadOpen, open.is_some());
        set(Flag::ThreadRunning, open.is_some() && s.running());
        set(
            Flag::ThreadWaiting,
            matches!(
                status,
                Some(ftll_protocol::ThreadStatus::NeedsApproval | ftll_protocol::ThreadStatus::NeedsInput)
            ),
        );
        set(Flag::ArchivedOpen, s.sidebar.archived_open());
        set(Flag::SidebarOpen, !s.sidebar.closed);
        // Self-update (U6)
        set(Flag::AppUpdatable, crate::app_update::updatable(s));
        set(Flag::PaletteOpen, s.palette.open);
        set(Flag::SettingsOpen, s.sidebar.settings);
        set(Flag::MachinesOpen, s.machines.open);
        set(
            Flag::Connected,
            matches!(s.store.connection, ftll_client::Connection::Connected { .. }) && s.outbox.is_some(),
        );
        set(Flag::ShellReady, s.store.shell.seq.is_some());
        set(Flag::IsMac, cfg!(target_os = "macos"));
        // Hub core
        let swarm = s.swarm_facts();
        set(Flag::SwarmOpen, swarm.open);
        set(Flag::SwarmOn, swarm.on);
        set(Flag::SwarmPaused, swarm.paused);
        set(Flag::SwarmStartable, swarm.startable);
        // Batches (H10)
        set(
            Flag::BatchStartable,
            !crate::captains::swarm::start::owners(s).is_empty(),
        );
        c
    }

    pub fn with(mut self, flag: Flag, on: bool) -> Self {
        if on {
            self.0 |= flag.bit();
        } else {
            self.0 &= !flag.bit();
        }
        self
    }

    pub fn has(self, flag: Flag) -> bool {
        self.0 & flag.bit() != 0
    }
}

/// A parsed clause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum When {
    Flag(Flag),
    Not(Box<When>),
    And(Box<When>, Box<When>),
    Or(Box<When>, Box<When>),
}

impl When {
    pub fn parse(text: &str) -> Result<When, String> {
        let mut p = Parser { text, at: 0 };
        let when = p.or()?;
        p.space();
        if p.at < text.len() {
            return Err(format!("unexpected “{}” in “{text}”", &text[p.at..]));
        }
        Ok(when)
    }

    pub fn holds(&self, c: Context) -> bool {
        match self {
            When::Flag(f) => c.has(*f),
            When::Not(w) => !w.holds(c),
            When::And(a, b) => a.holds(c) && b.holds(c),
            When::Or(a, b) => a.holds(c) || b.holds(c),
        }
    }

    /// The flags a clause requires on and off at its top level (`a && !b`): enough to see that
    /// two clauses can never hold at once.
    fn literals(&self, on: &mut u32, off: &mut u32) {
        match self {
            When::Flag(f) => *on |= f.bit(),
            When::Not(w) => {
                if let When::Flag(f) = **w {
                    *off |= f.bit();
                }
            }
            When::And(a, b) => {
                a.literals(on, off);
                b.literals(on, off);
            }
            When::Or(..) => {}
        }
    }
}

/// Whether two bindings' clauses can both hold at once. `None` is always. Exact for the usual
/// clauses (conjunctions of flags and their negations); for a clause with `||` it answers yes,
/// so a real overlap is never missed.
pub fn overlap(a: Option<&When>, b: Option<&When>) -> bool {
    let (mut a_on, mut a_off, mut b_on, mut b_off) = (0, 0, 0, 0);
    if let Some(a) = a {
        a.literals(&mut a_on, &mut a_off);
    }
    if let Some(b) = b {
        b.literals(&mut b_on, &mut b_off);
    }
    a_on & b_off == 0 && a_off & b_on == 0
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.text[self.at..].starts_with(char::is_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, token: &str) -> bool {
        self.space();
        if self.text[self.at..].starts_with(token) {
            self.at += token.len();
            true
        } else {
            false
        }
    }

    fn or(&mut self) -> Result<When, String> {
        let mut left = self.and()?;
        while self.eat("||") {
            left = When::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<When, String> {
        let mut left = self.unary()?;
        while self.eat("&&") {
            left = When::And(Box::new(left), Box::new(self.unary()?));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<When, String> {
        if self.eat("!") {
            return Ok(When::Not(Box::new(self.unary()?)));
        }
        if self.eat("(") {
            let inner = self.or()?;
            if !self.eat(")") {
                return Err(format!("a “(” is never closed in “{}”", self.text));
            }
            return Ok(inner);
        }
        self.space();
        let rest = &self.text[self.at..];
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
            .unwrap_or(rest.len());
        let name = &rest[..len];
        if name.is_empty() {
            return Err(format!("expected a name in “{}”", self.text));
        }
        self.at += len;
        Flag::named(name)
            .map(When::Flag)
            .ok_or_else(|| format!("“{name}” is not a when name"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clauses_parse_evaluate_and_know_when_they_exclude_each_other() {
        let open = Context::default().with(Flag::ThreadOpen, true);
        let w = When::parse("threadOpen && !(threadRunning || paletteOpen)").unwrap();
        assert!(w.holds(open));
        assert!(!w.holds(open.with(Flag::PaletteOpen, true)));
        assert!(When::parse("threadOpen &&").is_err());
        assert!(When::parse("nope").is_err());
        let on = When::parse("threadOpen").unwrap();
        let off = When::parse("!threadOpen && sidebarOpen").unwrap();
        assert!(!overlap(Some(&on), Some(&off)));
        assert!(overlap(Some(&on), None));
        assert!(overlap(Some(&on), Some(&When::parse("sidebarOpen").unwrap())));
    }
}
