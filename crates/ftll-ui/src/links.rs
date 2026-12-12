//! Deep links (N1): `ftll://` links the system opens with the app, from a browser, a terminal
//! (`open ftll://…`) or another app.
//!
//! - `ftll://thread/<id>` opens that thread (Copy, Link copies one). A link that arrives before
//!   the commander's threads have loaded waits for them.
//! - A pairing link (`ftll://<host>:<port>/#<code>.<fingerprint>`, or iroh's
//!   `ftll://<key>?relay=…#<code>`) opens Connect to a commander with it filled in. The person
//!   still presses Connect: a link from outside never pairs this app on its own.
//!
//! - N2: `ftll://new?prompt=…&project=…` opens a new thread with the prompt in its draft, never
//!   sent on its own ([`crate::prompt_links`]).
//!
//! Links come from outside the app, so each is checked before anything acts on it.

use crate::i18n::Translate;
use ftll_protocol::ThreadId;
use rune::Tx;

use crate::app::State;

/// The longest link this reads; a pairing link is well under it.
pub const MAX_LINK: usize = 4096;
const SCHEME: &str = "ftll://";
const THREAD: &str = "thread/";
const NEW: &str = "new";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    Thread(ThreadId),
    /// A pairing link, as received.
    Pair(String),
    /// N2: a new thread with this prompt in its draft.
    Prompt(crate::prompt_links::PromptLink),
}

/// Whether `url` is an `ftll://` link, for the transcript to follow in the app.
pub fn is_ftll(url: &str) -> bool {
    url.trim()
        .get(..SCHEME.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(SCHEME))
}

/// What `url` asks for, or why it can't be followed.
pub fn parse(url: &str) -> Result<Link, String> {
    parse_in(crate::theme::Language::English, url)
}

pub(crate) fn parse_in(language: crate::theme::Language, url: &str) -> Result<Link, String> {
    let url = url.trim();
    if url.len() > MAX_LINK {
        return Err(language.tr("That link is too long to be an FTLL link.").into());
    }
    let Some(rest) = url
        .get(..SCHEME.len())
        .filter(|s| s.eq_ignore_ascii_case(SCHEME))
        .map(|_| &url[SCHEME.len()..])
    else {
        return Err(language.tr("That isn't an ftll:// link.").into());
    };
    if let Some(id) = rest.strip_prefix(THREAD) {
        let id = id.trim_end_matches('/');
        let valid = !id.is_empty()
            && id.len() <= 128
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        return if valid {
            Ok(Link::Thread(ThreadId(id.to_owned())))
        } else {
            Err(language.tr("That thread link is not one FTLL wrote.").into())
        };
    }
    // N2: `ftll://new?…`, and nothing else that starts with "new".
    if let Some(query) = rest.strip_prefix(NEW)
        && (query.is_empty() || query.starts_with(['?', '/']))
    {
        return crate::prompt_links::parse_in(language, query).map(Link::Prompt);
    }
    ftll_client::remote::check(url)?;
    Ok(Link::Pair(url.to_owned()))
}

/// `App::on_open_url`'s hook.
pub fn on_open_url(s: &mut State, url: &str, tx: &mut Tx) {
    s.follow_link(url);
    // A link opened outside the window is still input. A machine picker or a
    // destination the app already knows can open on this frame.
    tx.animated();
}

impl State {
    /// Follows a deep link, or says why it can't.
    pub fn follow_link(&mut self, url: &str) {
        match parse_in(self.language(), url) {
            Ok(Link::Thread(thread)) => {
                self.links_pending = Some(thread);
                self.links_poll();
            }
            Ok(Link::Pair(link)) => {
                self.open_connect();
                if let Some(connect) = &mut self.machines.connect {
                    connect.link = rune::TextEdit::new(&link);
                    connect.link.focused = true;
                }
            }
            Ok(Link::Prompt(link)) => self.follow_prompt(link),
            Err(why) => self.notice = Some(why),
        }
    }

    /// Opens a linked thread once the commander's threads are here; says so when it isn't
    /// among them.
    pub(crate) fn links_poll(&mut self) -> bool {
        let Some(thread) = self.links_pending.clone() else {
            return false;
        };
        if self.store.shell.thread(&thread).is_some() {
            self.links_pending = None;
            // Out of a screen that would cover it.
            self.sidebar.settings = false;
            self.machines.open = false;
            self.open_thread(thread);
            return true;
        }
        if self.store.shell.seq.is_some() {
            self.links_pending = None;
            self.notice = Some(
                self.tr("That thread isn't on this commander, or it was deleted.")
                    .into(),
            );
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_read_strictly() {
        assert_eq!(
            parse("ftll://thread/thr_0a1b2c"),
            Ok(Link::Thread(ThreadId("thr_0a1b2c".into())))
        );
        assert_eq!(
            parse(" FTLL://thread/thr_1/ "),
            Ok(Link::Thread(ThreadId("thr_1".into())))
        );
        for bad in [
            "https://thread/thr_1",
            "ftll://thread/",
            "ftll://thread/../../etc",
            "ftll://thread/thr_1?x=<script>",
            "ftll://studio.local:7420",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(parse(&format!("ftll://thread/{}", "a".repeat(MAX_LINK))).is_err());
    }
}
