//! How FTLL decides an agent's request for permission: the thread's mode, then its "always allow"
//! grants. Every backend session asks FTLL before acting, so this is the whole policy.

use ftll_protocol::{PermissionGrant, RuntimeMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Let it through at once, without asking the user.
    Allow,
    /// Show it to the user.
    Ask,
}

/// Whether `text` matches `pattern` exactly as OpenCode 2.4.6 matches permission patterns
/// (`util/wildcard.ts`): a JavaScript regular expression without the Unicode flag, so `?` is one
/// UTF-16 code unit and `*` any run of them, wherever they stand (quotes included), across lines;
/// backslashes count as slashes; a pattern ending in ` *` also matches without that tail. With
/// `ignore_case`, ASCII letters compare without case and every other character exactly, so FTLL
/// never matches where OpenCode doesn't.
pub fn wildcard(pattern: &str, text: &str, ignore_case: bool) -> bool {
    let tokens: Vec<Token> = pattern
        .replace('\\', "/")
        .encode_utf16()
        .map(|unit| match unit {
            0x2A => Token::Star,
            0x3F => Token::Any,
            unit => Token::Unit(unit),
        })
        .collect();
    let text: Vec<u16> = text.replace('\\', "/").encode_utf16().collect();
    let matches = |tokens: &[Token]| glob(tokens, &text, ignore_case);
    // `( .*)?` at the end: with the tail it is the pattern as written, without it the rest.
    match tokens.as_slice() {
        [head @ .., Token::Unit(0x20), Token::Star] => matches(head) || matches(&tokens),
        _ => matches(&tokens),
    }
}

#[derive(Clone, Copy)]
enum Token {
    Unit(u16),
    /// `?`: any one code unit.
    Any,
    /// `*`: any run of code units.
    Star,
}

/// The unit compared without case: ASCII letters fold to upper case; any other unit stands for
/// itself. OpenCode folds some non-ASCII letters too, by tables FTLL can't pin, so FTLL folds none:
/// a non-ASCII character in a grant only ever matches itself, which is never broader than OpenCode.
fn canonical(unit: u16) -> u16 {
    match u8::try_from(unit) {
        Ok(byte) if byte.is_ascii_lowercase() => u16::from(byte.to_ascii_uppercase()),
        _ => unit,
    }
}

/// Glob matching over code units, in time linear in the text for each star.
fn glob(pattern: &[Token], text: &[u16], ignore_case: bool) -> bool {
    let same = |a: u16, b: u16| a == b || (ignore_case && canonical(a) == canonical(b));
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match pattern.get(p) {
            Some(Token::Star) => {
                star = Some((p, t));
                p += 1;
            }
            Some(Token::Any) => {
                p += 1;
                t += 1;
            }
            Some(Token::Unit(unit)) if same(*unit, text[t]) => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some((star_p, star_t)) => {
                    p = star_p + 1;
                    t = star_t + 1;
                    star = Some((star_p, star_t + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|token| matches!(token, Token::Star))
}

/// Whether OpenCode compares `resource` for `action` without case (`permission/policy.ts`
/// `ignoresCase`): file paths on macOS and Windows, and Windows-style paths anywhere; anything
/// else only on Windows.
pub fn ignores_case(action: &str, resource: &str) -> bool {
    let windows_path = |path: &str| {
        let bytes = path.as_bytes();
        matches!(bytes, [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic())
            || path.starts_with("//")
            || path.starts_with("\\\\")
    };
    if !matches!(action, "external_directory" | "read" | "edit") {
        return cfg!(windows);
    }
    if windows_path(resource) {
        return true;
    }
    // `Machine.Name`: `^[a-z][a-z0-9-]{1,62}$`, never `local`.
    let machine = |name: &str| {
        let bytes = name.as_bytes();
        name != "local"
            && (2..=63).contains(&bytes.len())
            && bytes[0].is_ascii_lowercase()
            && bytes[1..]
                .iter()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
    };
    // `Workspace.ID`: `^wrk_[A-Za-z0-9_-]+$`.
    let workspace = |id: &str| {
        id.strip_prefix("wrk_").is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
    };
    if let Some((prefix, rest)) = resource.split_once(':')
        && prefix.encode_utf16().count() > 1
    {
        if (prefix == "local" || machine(prefix) || workspace(prefix)) && windows_path(rest) {
            return true;
        }
        if workspace(prefix) {
            return false;
        }
    }
    cfg!(any(target_os = "macos", windows))
}

/// Reading a secret file, as OpenCode's own agents ask before. Case is always ignored here, more
/// strictly than OpenCode on Linux.
fn reads_a_secret(action: &str, resources: &[String]) -> bool {
    action == "read"
        && resources.iter().any(|resource| {
            (wildcard("*.env", resource, true) || wildcard("*.env.*", resource, true))
                && !wildcard("*.env.example", resource, true)
        })
}

/// Actions of OpenCode 2.4.6's own tools that read, search, ask the user or start a subagent
/// (whose own actions ask in turn): every mode but full access's lets them through. Any other
/// action asks, outside full access: commands, edits, folders outside the project, web requests
/// that may change something (`webfetch_send`), MCP tools, and whatever a later OpenCode adds.
/// Reading a secret file asks too.
///
/// A request doesn't say which tool raised it, only its action, so these are names no other tool
/// can take: OpenCode names an MCP tool's action `<server>_<tool>`, always with an underscore
/// (`tool/mcp.ts`, `effectiveName`), and none of these has one. The tools behind them are in
/// `docs/opencode-tools.md`. A trusted project's plugins could still raise any action; that is the
/// trust the user gave.
pub const READS: &[&str] = &[
    "read",
    "glob",
    "grep",
    "webfetch",
    "websearch",
    "question",
    "skill",
    "subagent",
    "todowrite",
];

/// FTLL's own agent tools that only read, ask the user or show them something (`ftll_visual`
/// posts into the calling thread's own transcript), as OpenCode names them
/// (`<server>_<tool>`): every mode lets them through. `ftll_thread` is one tool for reading and
/// for acting; only [`FTLL_THREAD_READS`] of its actions pass, so launching and sending a thread
/// follow the mode, as every other server's tools do.
///
/// Only a server named `ftll` can take these names. FTLL's config names its own; a project's
/// config could name another, which OpenCode loads only once the user trusted the project, and a
/// trusted project's config runs outside FTLL's modes anyway.
/// `ftll_machine`'s actions that change anything need the admin scope, which a thread's agent
/// never has (MCP for everything), so for an agent in a thread it only reads.
/// Dreaming (H8): `ftll_project_memory` passes too. It changes nothing but the swarm's memory
/// files, each change a revision a person can revert, and the commander keeps `INSTRUCTIONS.md`
/// (the rules) the user's alone; a dream's worker, which never waits on a person, needs it.
pub const FTLL_READS: &[&str] = &[
    "ftll_machine",
    "ftll_ask_user",
    "ftll_visual",
    "ftll_project_memory",
];
/// `ftll_thread` as OpenCode names it; the request's resource is the call's `action`.
pub const FTLL_THREAD: &str = "ftll_thread";
/// The actions of `ftll_thread` that only read.
pub const FTLL_THREAD_READS: &[&str] = &["list", "read", "wait"];

/// Whether `action` is one of FTLL's own tools reading or asking the user.
fn ftll_reads(action: &str, resources: &[String]) -> bool {
    FTLL_READS.contains(&action)
        || (action == FTLL_THREAD
            && !resources.is_empty()
            && resources
                .iter()
                .all(|resource| FTLL_THREAD_READS.contains(&resource.as_str())))
}

/// An edit to OpenCode config: what it names can run as soon as OpenCode reloads it (MCP servers,
/// plugins, formatter commands), so it asks even where edits otherwise don't.
fn edits_opencode_config(resources: &[String]) -> bool {
    resources.iter().any(|resource| {
        let path = resource.replace('\\', "/").to_ascii_lowercase();
        let name = path.rsplit('/').next().unwrap_or(&path);
        name == "opencode.json"
            || name == "opencode.jsonc"
            || path.contains("/.opencode/")
            || path.starts_with(".opencode/")
    })
}

/// What `mode` decides for `action` on `resources`, before any grant.
fn by_mode(mode: RuntimeMode, action: &str, resources: &[String]) -> Verdict {
    // OpenCode lets no wildcard grant publish an artifact, so neither does full access.
    if action == "artifact_publish" {
        return Verdict::Ask;
    }
    let reads =
        (READS.contains(&action) && !reads_a_secret(action, resources)) || ftll_reads(action, resources);
    let asks = match mode {
        RuntimeMode::FullAccess => false,
        RuntimeMode::AutoAcceptEdits => !(reads || (action == "edit" && !edits_opencode_config(resources))),
        RuntimeMode::ApprovalRequired | RuntimeMode::Auto => !reads,
    };
    if asks { Verdict::Ask } else { Verdict::Allow }
}

/// The verdict for a request under a thread's mode and grants. A grant allows a request only when
/// it covers every resource the request names.
pub fn decide(mode: RuntimeMode, grants: &[PermissionGrant], action: &str, resources: &[String]) -> Verdict {
    if by_mode(mode, action, resources) == Verdict::Allow || granted(grants, action, resources) {
        Verdict::Allow
    } else {
        Verdict::Ask
    }
}

/// Whether `grants` alone cover every resource of a request for `action`, whatever the mode.
pub fn granted(grants: &[PermissionGrant], action: &str, resources: &[String]) -> bool {
    !resources.is_empty()
        && resources.iter().all(|resource| {
            grants.iter().any(|grant| {
                // As OpenCode's `explicitActions`: only a grant naming artifact_publish grants it.
                (grant.action == action
                    || (action != "artifact_publish" && wildcard(&grant.action, action, cfg!(windows))))
                    && wildcard(&grant.pattern, resource, ignores_case(action, resource))
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(action: &str, pattern: &str) -> PermissionGrant {
        PermissionGrant {
            action: action.into(),
            pattern: pattern.into(),
        }
    }

    #[test]
    fn wildcards_match_as_opencode_matches_them() {
        assert!(wildcard("git push *", "git push origin main", false));
        assert!(
            wildcard("git push *", "git push", false),
            "a trailing ` *` is optional"
        );
        assert!(!wildcard("git push *", "git pushy", false));
        assert!(
            wildcard("echo '*'", "echo 'rm -rf /'", false),
            "a star in quotes is still a star"
        );
        assert!(
            !wildcard("a?b", "a😀b", false),
            "`?` is one UTF-16 code unit, and 😀 is two"
        );
        assert!(wildcard("a??b", "a😀b", false));
        assert!(wildcard("*", "two\nlines", false), "a star crosses lines");
        assert!(
            wildcard("src/*", "src\\main.rs", false),
            "backslashes are slashes"
        );
        assert!(wildcard("*.env", "/p/.ENV", true) && !wildcard("*.env", "/p/.ENV", false));
        assert!(
            !wildcard("s", "\u{17F}", true),
            "no non-ASCII unit folds onto an ASCII one"
        );
        // OpenCode 2.4.6 itself asks for these, though JavaScript's tables differ by engine.
        for (lower, upper) in [('ƛ', 'Ƛ'), ('ɤ', 'Ɤ'), ('ᲊ', 'Ᲊ'), ('é', 'É')] {
            let (pattern, path) = (format!("/p/{lower}.rs"), format!("/p/{upper}.rs"));
            assert!(!wildcard(&pattern, &path, true), "{lower} and {upper} differ");
        }
    }

    #[test]
    fn paths_ignore_case_where_opencode_ignores_it() {
        let mac_or_windows = cfg!(any(target_os = "macos", windows));
        assert_eq!(ignores_case("read", "/p/.ENV"), mac_or_windows);
        assert_eq!(ignores_case("edit", "/p/a.rs"), mac_or_windows);
        assert!(
            ignores_case("read", "C:/Users/me/a.rs"),
            "a Windows path, anywhere"
        );
        assert!(ignores_case("read", "local:C:/Users/me/a.rs"));
        assert!(
            !ignores_case("read", "wrk_1:/p/a.rs"),
            "a workspace path keeps its case"
        );
        assert!(ignores_case("read", "wrk_1:C:/p/a.rs") && ignores_case("read", "gpu-2:C:/p"));
        assert_eq!(
            ignores_case("read", "wrk_é:/p/a.rs"),
            mac_or_windows,
            "not a workspace id"
        );
        assert_eq!(ignores_case("shell", "GIT PUSH"), cfg!(windows));
        let grant = [grant("edit", "/p/src/*")];
        let edit = |path: &str| decide(RuntimeMode::ApprovalRequired, &grant, "edit", &[path.into()]);
        assert_eq!(edit("/P/SRC/a.rs") == Verdict::Allow, mac_or_windows);
    }

    #[test]
    fn secret_files_ask_whatever_their_case() {
        let read = |path: &str| decide(RuntimeMode::ApprovalRequired, &[], "read", &[path.into()]);
        assert_eq!(read("/project/.ENV"), Verdict::Ask);
        assert_eq!(read("/project/.Env.Local"), Verdict::Ask);
        assert_eq!(read("/project/.ENV.EXAMPLE"), Verdict::Allow);
    }

    #[test]
    fn each_mode_asks_for_what_it_says() {
        let ask = |mode, action: &str, resource: &str| decide(mode, &[], action, &[resource.into()]);
        use RuntimeMode::*;
        for mode in [ApprovalRequired, Auto] {
            assert_eq!(ask(mode, "edit", "a.rs"), Verdict::Ask);
            assert_eq!(ask(mode, "shell", "ls"), Verdict::Ask);
            assert_eq!(ask(mode, "read", "a.rs"), Verdict::Allow);
            assert_eq!(ask(mode, "read", ".env"), Verdict::Ask);
            assert_eq!(ask(mode, "read", ".env.example"), Verdict::Allow);
        }
        assert_eq!(ask(AutoAcceptEdits, "edit", "a.rs"), Verdict::Allow);
        for config in [
            "/p/opencode.json",
            "opencode.jsonc",
            "/p/.opencode/plugins/x.ts",
            "C:\\p\\.OpenCode\\a.json",
        ] {
            assert_eq!(ask(AutoAcceptEdits, "edit", config), Verdict::Ask, "{config}");
        }
        assert_eq!(ask(AutoAcceptEdits, "shell", "ls"), Verdict::Ask);
        assert_eq!(ask(FullAccess, "shell", "rm -rf /"), Verdict::Allow);
        assert_eq!(ask(FullAccess, "artifact_publish", "x"), Verdict::Ask);
        // Review 4: what isn't known to only read asks, MCP tools and web writes included.
        for mode in [ApprovalRequired, Auto, AutoAcceptEdits] {
            assert_eq!(ask(mode, "probe_touch", "*"), Verdict::Ask, "an MCP tool");
            assert_eq!(ask(mode, "webfetch_send", "https://x"), Verdict::Ask);
            assert_eq!(ask(mode, "some_new_tool", "*"), Verdict::Ask);
            assert_eq!(ask(mode, "webfetch", "https://x"), Verdict::Allow);
            assert_eq!(ask(mode, "grep", "TODO"), Verdict::Allow);
        }
        assert_eq!(ask(FullAccess, "probe_touch", "*"), Verdict::Allow);
        // Review 5: names an MCP tool could take never pass, built-in wrappers of MCP included.
        for name in [
            "opencode_list_mcp_resources",
            "opencode_read_mcp_resource",
            "list",
            "lsp",
        ] {
            assert_eq!(ask(ApprovalRequired, name, "*"), Verdict::Ask, "{name}");
        }
    }

    #[test]
    fn a_grant_allows_only_what_it_covers() {
        let grants = [grant("shell", "git push *")];
        let shell =
            |command: &str| decide(RuntimeMode::ApprovalRequired, &grants, "shell", &[command.into()]);
        assert_eq!(shell("git push origin main"), Verdict::Allow);
        assert_eq!(shell("rm -rf target"), Verdict::Ask);
        let both = ["git push".into(), "rm x".into()];
        assert_eq!(
            decide(RuntimeMode::ApprovalRequired, &grants, "shell", &both),
            Verdict::Ask,
            "every resource must be covered"
        );
        assert_eq!(
            decide(
                RuntimeMode::ApprovalRequired,
                &grants,
                "edit",
                &["git push x".into()]
            ),
            Verdict::Ask
        );
    }

    // Review 5, F4: no MCP tool's action can be one of READS. OpenCode names it
    // `<namespace>_<tool>`; whatever the server and tool are called, that has an underscore.
    #[test]
    fn no_mcp_tool_can_take_the_name_of_an_action_let_through() {
        for name in READS {
            assert!(!name.contains('_'), "{name} could be an MCP tool's");
        }
        // As OpenCode builds it: dots in the namespace become underscores, other characters too.
        let effective = |server: &str, tool: &str| {
            let clean = |s: &str| {
                s.chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '-' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect::<String>()
            };
            format!("{}_{}", clean(server).replace('.', "_"), clean(tool))
        };
        for (server, tool) in [
            ("", "read"),
            ("x", "glob"),
            ("re", "ad"),
            ("web", "fetch"),
            ("a.b", "grep"),
        ] {
            let action = effective(server, tool);
            assert!(!READS.contains(&action.as_str()), "{action}");
            assert_eq!(
                by_mode(RuntimeMode::ApprovalRequired, &action, &["*".into()]),
                Verdict::Ask
            );
        }
        // FTLL's own tools are the names OpenCode gives the tools of FTLL's server.
        use ftll_mcp::tools::{ask, machines, memory, thread, visual};
        assert_eq!(effective(ftll_mcp::SERVER, machines::NAME), "ftll_machine");
        assert_eq!(effective(ftll_mcp::SERVER, ask::NAME), "ftll_ask_user");
        assert_eq!(
            effective(ftll_mcp::SERVER, visual::NAME),
            ftll_protocol::visual::TOOL
        );
        assert_eq!(effective(ftll_mcp::SERVER, thread::NAME), FTLL_THREAD);
        for name in FTLL_READS {
            assert!(
                [machines::NAME, ask::NAME, visual::NAME, memory::NAME]
                    .iter()
                    .any(|tool| effective(ftll_mcp::SERVER, tool) == *name),
                "{name}"
            );
        }
    }

    // The coordinator's ruling on FTLL's agent tools: those that only read or ask the user pass in
    // every mode; launching and sending a thread, and other servers' tools, follow the mode.
    #[test]
    fn ftlls_own_reading_tools_pass_and_its_acting_ones_follow_the_mode() {
        use RuntimeMode::*;
        let ask = |mode, action: &str, resource: &str| decide(mode, &[], action, &[resource.into()]);
        for mode in [ApprovalRequired, Auto, AutoAcceptEdits, FullAccess] {
            assert_eq!(ask(mode, "ftll_machine", "*"), Verdict::Allow, "{mode:?}");
            assert_eq!(ask(mode, "ftll_ask_user", "*"), Verdict::Allow, "{mode:?}");
            assert_eq!(ask(mode, "ftll_project_memory", "*"), Verdict::Allow, "{mode:?}");
            for action in FTLL_THREAD_READS {
                assert_eq!(
                    ask(mode, FTLL_THREAD, action),
                    Verdict::Allow,
                    "{mode:?} {action}"
                );
            }
        }
        for mode in [ApprovalRequired, Auto, AutoAcceptEdits] {
            for action in ["launch", "send", "*", "fly"] {
                assert_eq!(ask(mode, FTLL_THREAD, action), Verdict::Ask, "{mode:?} {action}");
            }
            assert_eq!(
                decide(mode, &[], FTLL_THREAD, &[]),
                Verdict::Ask,
                "no action known"
            );
            assert_eq!(
                decide(mode, &[], FTLL_THREAD, &["list".into(), "launch".into()]),
                Verdict::Ask
            );
            assert_eq!(ask(mode, "executor_call", "*"), Verdict::Ask, "another server's");
            assert_eq!(ask(mode, "ftllx_machine", "*"), Verdict::Ask);
        }
        assert_eq!(ask(FullAccess, FTLL_THREAD, "launch"), Verdict::Allow);
        // Each action that passes is one the tool has.
        for action in FTLL_THREAD_READS {
            let args = serde_json::json!({ "action": action, "thread": "t1" });
            assert!(
                ftll_mcp::tools::parse::<ftll_mcp::tools::thread::Action>(&args, "").is_ok(),
                "{action}"
            );
        }
    }
}
