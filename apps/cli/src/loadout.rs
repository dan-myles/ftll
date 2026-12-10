//! `ftll loadout`: agent config (MCP servers, skills, agents, rules, settings) kept on the commander
//! and pushed to every machine. See `docs/COMMANDER.md` §2.6.
//!
//! ```text
//! ftll loadout list | show NAME | new NAME [--extends a,b] [--description TEXT] | edit NAME | delete NAME
//! ftll loadout add NAME mcp SERVER [--env K=V]… [--cwd DIR] -- COMMAND [ARGS…]
//! ftll loadout add NAME mcp SERVER --url URL [--header K=V]…
//! ftll loadout add NAME skill DIR | agent FILE.md | rule FILE.md|- [--name N] | setting KEY=VALUE | deadbolt-mcp
//! ftll loadout add NAME mcp SERVER --broker 'ALIAS=URL,bearer=deadbolt://…,env=KEY' -- COMMAND [ARGS…]
//! ftll loadout rm NAME ITEM
//! ftll loadout assign|unassign NAME [--global | --project P | --machine M]
//! ftll loadout resolve [--machine M] [--project P]
//! ftll loadout status
//! ftll loadout sync [--machine M]
//! ftll loadout import [--from claude|opencode|codex|cursor|all] [--name N] [--dry-run] [--yes] [--no-secrets]
//! ftll loadout export NAME DIR | apply-dir DIR
//! ```
//!
//! Every command takes `--port N` and `--data-dir D` (this machine's commander) and `--json`.

pub mod connect;
pub mod import;
pub mod portable;

use std::collections::BTreeMap;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ftll_link::Link;
use ftll_protocol::config::{
    self, AgentMode, Assignment, Effective, Expect, Item, Kind, Loadout, MachineState, McpServer, Rule,
    Saved, Scope, SecretValue, Setting, SkillFile, Summary, Took, Transport,
};
use ftll_protocol::{Command, ProjectId, Reply};

use connect::Target;

pub const USAGE: &str = "\
ftll loadout list | show NAME | new NAME [--extends a,b] [--description TEXT] | edit NAME | delete NAME
ftll loadout add NAME mcp SERVER [--env K=V]... [--cwd DIR] -- COMMAND [ARGS...]
ftll loadout add NAME mcp SERVER --url URL [--header K=V]...
ftll loadout add NAME skill DIR | agent FILE.md | rule FILE.md|- [--name N] | setting KEY=VALUE | deadbolt-mcp
ftll loadout add NAME mcp SERVER --broker 'ALIAS=URL,bearer=deadbolt://...,env=KEY[,base-env=NAME]' -- COMMAND
ftll loadout rm NAME ITEM
ftll loadout assign|unassign NAME [--global | --project P | --machine M]
ftll loadout resolve [--machine M] [--project P]
ftll loadout status | sync [--machine M]
ftll loadout import [--from claude|opencode|codex|cursor|all] [--name N] [--dry-run] [--yes] [--no-secrets]
ftll loadout export NAME DIR | apply-dir DIR
(each takes --port N, --data-dir D and --json)";

/// A failure to print: usage mistakes exit 2, everything else 1.
#[derive(Debug)]
pub enum Failure {
    Usage(String),
    Failed(String),
}

impl Failure {
    pub fn failed(message: impl Into<String>) -> Self {
        Failure::Failed(message.into())
    }

    pub fn exit(self, usage: &str) -> ExitCode {
        match self {
            Failure::Usage(message) => {
                eprintln!("ftll: {message}\nusage: {usage}");
                ExitCode::from(2)
            }
            Failure::Failed(message) => {
                eprintln!("ftll: {message}");
                ExitCode::FAILURE
            }
        }
    }
}

pub fn run_async<T>(future: impl Future<Output = Result<T, Failure>>) -> Result<T, Failure> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| Failure::failed(error.to_string()))?
        .block_on(future)
}

/// The words and flags of one command line, after the common ones are taken.
pub struct Args {
    pub target: Target,
    pub json: bool,
    pub words: Vec<String>,
    pub flags: BTreeMap<String, Vec<String>>,
    /// After `--`.
    pub rest: Vec<String>,
}

/// Flags that take no value.
const SWITCHES: [&str; 6] = [
    "--global",
    "--json",
    "--dry-run",
    "--yes",
    "--no-secrets",
    "--stdin",
];

impl Args {
    pub fn parse(args: Vec<String>) -> Result<Self, Failure> {
        let mut parsed = Args {
            target: Target::defaults()?,
            json: false,
            words: Vec::new(),
            flags: BTreeMap::new(),
            rest: Vec::new(),
        };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if parsed.target.take(&arg, &mut args)? {
                continue;
            }
            if arg == "--" {
                parsed.rest = args.by_ref().collect();
                break;
            }
            if arg == "--json" {
                parsed.json = true;
            } else if SWITCHES.contains(&arg.as_str()) {
                parsed.flags.entry(arg).or_default();
            } else if let Some(flag) = arg.strip_prefix("--") {
                let (flag, value) = match flag.split_once('=') {
                    Some((flag, value)) => (format!("--{flag}"), value.to_owned()),
                    None => {
                        let value = args
                            .next()
                            .ok_or_else(|| Failure::Usage(format!("{arg} needs a value")))?;
                        (arg.clone(), value)
                    }
                };
                parsed.flags.entry(flag).or_default().push(value);
            } else {
                parsed.words.push(arg);
            }
        }
        Ok(parsed)
    }

    pub fn flag(&self, name: &str) -> Option<&str> {
        self.flags
            .get(name)
            .and_then(|values| values.last())
            .map(String::as_str)
    }

    pub fn has(&self, name: &str) -> bool {
        self.flags.contains_key(name)
    }

    pub fn all(&self, name: &str) -> &[String] {
        self.flags.get(name).map(Vec::as_slice).unwrap_or_default()
    }

    /// Fails on any flag not in `known`.
    pub fn only(&self, known: &[&str]) -> Result<(), Failure> {
        match self.flags.keys().find(|flag| !known.contains(&flag.as_str())) {
            Some(flag) => Err(Failure::Usage(format!("unknown argument {flag}"))),
            None => Ok(()),
        }
    }
}

pub fn run(args: Vec<String>) -> ExitCode {
    match command(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(USAGE),
    }
}

fn command(args: Vec<String>) -> Result<(), Failure> {
    let args = Args::parse(args)?;
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["list"] => {
            args.only(&[])?;
            list(&args)
        }
        ["show", name] => {
            args.only(&[])?;
            show(&args, name)
        }
        ["new", name] => {
            args.only(&["--extends", "--description"])?;
            new(&args, name)
        }
        ["edit", name] => {
            args.only(&[])?;
            edit(&args, name)
        }
        ["delete", name] => {
            args.only(&[])?;
            change(
                &args,
                config::Command::LoadoutDelete {
                    name: (*name).to_owned(),
                },
            )
        }
        ["add", name, kind, spec @ ..] => {
            args.only(&["--env", "--cwd", "--url", "--header", "--name", "--broker"])?;
            add(&args, name, kind, spec)
        }
        ["rm", name, item] => {
            args.only(&[])?;
            remove(&args, name, item)
        }
        ["assign" | "unassign", name] => {
            args.only(&["--global", "--project", "--machine"])?;
            assign(&args, words[0] == "assign", name)
        }
        ["resolve"] => {
            args.only(&["--machine", "--project"])?;
            resolve(&args)
        }
        ["status"] => {
            args.only(&[])?;
            status(&args)
        }
        ["sync"] => {
            args.only(&["--machine"])?;
            sync(&args)
        }
        ["import"] => {
            args.only(&[
                "--from",
                "--name",
                "--dry-run",
                "--yes",
                "--no-secrets",
                "--home",
                "--project-dir",
            ])?;
            import_command(&args)
        }
        ["export", name, dir] => {
            args.only(&[])?;
            export(&args, name, Path::new(dir))
        }
        ["apply-dir", dir] => {
            args.only(&[])?;
            apply_dir(&args, Path::new(dir))
        }
        _ => Err(Failure::Usage(format!(
            "unknown loadout command {:?}",
            words.join(" ")
        ))),
    }
}

pub fn print_json(value: &impl serde::Serialize) -> Result<(), Failure> {
    let text = serde_json::to_string_pretty(value).map_err(|error| Failure::failed(error.to_string()))?;
    println!("{text}");
    Ok(())
}

async fn link(args: &Args) -> Result<Link, Failure> {
    args.target.link("ftll loadout").await
}

/// One command on a fresh link.
fn ask(args: &Args, command: config::Command) -> Result<config::Reply, Failure> {
    run_async(async {
        let link = link(args).await?;
        let reply = connect::call(&link, command).await;
        link.close("done");
        reply
    })
}

fn change(args: &Args, command: config::Command) -> Result<(), Failure> {
    let reply = ask(args, command)?;
    if args.json {
        return print_json(&reply);
    }
    match reply {
        config::Reply::Changed { rev, changed: true } => println!("Done: the config is at {rev} now."),
        config::Reply::Changed { rev, changed: false } => {
            println!("Nothing to change: it already was so ({rev}).")
        }
        other => return Err(Failure::failed(format!("the commander answered {other:?}"))),
    }
    Ok(())
}

// list, show

fn kinds(counts: &BTreeMap<Kind, u32>) -> String {
    if counts.is_empty() {
        return "empty".into();
    }
    counts
        .iter()
        .map(|(kind, n)| format!("{n} {kind}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn scopes(scopes: &[Scope]) -> String {
    if scopes.is_empty() {
        return "not assigned".into();
    }
    scopes.iter().map(Scope::to_string).collect::<Vec<_>>().join(", ")
}

/// Prints `rows` as columns under `header`.
pub fn table(header: &[&str], rows: &[Vec<String>]) {
    let mut widths: Vec<usize> = header.iter().map(|h| h.len()).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }
    let line = |cells: Vec<String>| {
        let mut out = String::new();
        for (i, cell) in cells.iter().enumerate() {
            if i + 1 == cells.len() {
                out.push_str(cell);
            } else {
                out.push_str(&format!("{cell:<width$}  ", width = widths[i]));
            }
        }
        println!("{}", out.trim_end());
    };
    line(header.iter().map(|h| (*h).to_owned()).collect());
    for row in rows {
        line(row.clone());
    }
}

fn list(args: &Args) -> Result<(), Failure> {
    let reply = ask(args, config::Command::LoadoutList)?;
    if args.json {
        return print_json(&reply);
    }
    let config::Reply::Loadouts { loadouts } = reply else {
        return Err(Failure::failed(format!("the commander answered {reply:?}")));
    };
    if loadouts.is_empty() {
        println!(
            "No loadouts yet. Make one with `ftll loadout new NAME`, or copy what this machine has with \
             `ftll loadout import --dry-run`."
        );
        return Ok(());
    }
    let rows: Vec<Vec<String>> = loadouts
        .iter()
        .map(|summary: &Summary| {
            vec![
                summary.name.clone(),
                kinds(&summary.items),
                if summary.extends.is_empty() {
                    "-".into()
                } else {
                    summary.extends.join(", ")
                },
                scopes(&summary.assigned),
                summary.revision.to_string(),
            ]
        })
        .collect();
    table(&["LOADOUT", "ITEMS", "EXTENDS", "ASSIGNED", "CHANGED"], &rows);
    Ok(())
}

fn get(link: &Link, name: &str) -> impl Future<Output = Result<Saved, Failure>> {
    let command = config::Command::LoadoutGet {
        name: name.to_owned(),
    };
    async move {
        match connect::call(link, command).await? {
            config::Reply::Loadout { saved } => Ok(*saved),
            other => Err(Failure::failed(format!("the commander answered {other:?}"))),
        }
    }
}

fn show(args: &Args, name: &str) -> Result<(), Failure> {
    let reply = ask(
        args,
        config::Command::LoadoutGet {
            name: name.to_owned(),
        },
    )?;
    if args.json {
        return print_json(&reply);
    }
    let config::Reply::Loadout { saved } = reply else {
        return Err(Failure::failed(format!("the commander answered {reply:?}")));
    };
    println!(
        "# {} — changed at {}, {}",
        saved.loadout.name,
        saved.revision,
        scopes(&saved.assigned)
    );
    print!("{}", yaml(&saved.loadout)?);
    Ok(())
}

fn yaml(loadout: &Loadout) -> Result<String, Failure> {
    serde_norway::to_string(loadout).map_err(|error| Failure::failed(error.to_string()))
}

// new, edit, add, rm

fn new(args: &Args, name: &str) -> Result<(), Failure> {
    let mut loadout = Loadout::new(name);
    if let Some(extends) = args.flag("--extends") {
        loadout.extends = extends
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
    }
    if let Some(description) = args.flag("--description") {
        loadout.description = description.to_owned();
    }
    loadout.validate().map_err(Failure::failed)?;
    change(
        args,
        config::Command::LoadoutPut {
            loadout,
            expect: Expect::New,
        },
    )
}

fn edit(args: &Args, name: &str) -> Result<(), Failure> {
    let saved = run_async(async {
        let link = link(args).await?;
        get(&link, name).await
    })?;
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .unwrap_or_else(|_| "vi".into());
    let original = yaml(&saved.loadout)?;
    let file = std::env::temp_dir().join(format!("ftll-loadout-{name}-{}.yaml", std::process::id()));
    std::fs::write(&file, &original).map_err(|error| Failure::failed(error.to_string()))?;
    let edited = loop {
        let status = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("{editor} \"$1\""))
            .arg("sh")
            .arg(&file)
            .status()
            .map_err(|error| Failure::failed(format!("could not start {editor}: {error}")))?;
        if !status.success() {
            return Err(Failure::failed(format!(
                "{editor} exited with {status}; nothing changed"
            )));
        }
        let text = std::fs::read_to_string(&file).map_err(|error| Failure::failed(error.to_string()))?;
        if text == original {
            let _ = std::fs::remove_file(&file);
            println!("No changes.");
            return Ok(());
        }
        let checked = serde_norway::from_str::<Loadout>(&text)
            .map_err(|error| error.to_string())
            .and_then(|loadout| {
                if loadout.name != name {
                    return Err(format!("the name must stay {name}; make a new loadout to rename"));
                }
                loadout.validate().map(|()| loadout)
            });
        match checked {
            Ok(loadout) => break loadout,
            Err(error) => {
                eprintln!("That doesn't read as a loadout: {error}");
                if !confirm("Edit again?", true)? {
                    println!("Nothing changed. Your edit is in {}.", file.display());
                    return Ok(());
                }
            }
        }
    };
    let _ = std::fs::remove_file(&file);
    change(
        args,
        config::Command::LoadoutPut {
            loadout: edited,
            expect: Expect::At {
                revision: saved.revision,
            },
        },
    )
}

/// Asks a yes or no question on the terminal.
pub fn confirm(question: &str, default: bool) -> Result<bool, Failure> {
    if !std::io::stdin().is_terminal() {
        return Err(Failure::failed(format!(
            "{question} needs an answer, and this isn't a terminal; pass --yes"
        )));
    }
    print!("{question} [{}] ", if default { "Y/n" } else { "y/N" });
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|error| Failure::failed(error.to_string()))?;
    Ok(match line.trim().to_ascii_lowercase().as_str() {
        "" => default,
        answer => answer.starts_with('y'),
    })
}

pub fn pair(text: &str, flag: &str) -> Result<(String, String), Failure> {
    text.split_once('=')
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .ok_or_else(|| Failure::Usage(format!("{flag} takes KEY=VALUE, not {text:?}")))
}

/// Moves values that look like secrets into the commander's secret store, returning the value
/// to keep in the item.
pub fn secretize(server: &str, key: &str, value: String, moved: &mut Vec<(String, String)>) -> String {
    if import::looks_secret(key, &value) {
        let name = import::item_name(&format!("{server}_{key}"))
            .to_ascii_uppercase()
            .replace(['-', '.'], "_");
        moved.push((name.clone(), value));
        return format!("secret:{name}");
    }
    value
}

fn add(args: &Args, name: &str, kind: &str, spec: &[&str]) -> Result<(), Failure> {
    let mut moved = Vec::new();
    let mut uploads: Vec<import::LocalFile> = Vec::new();
    let item = match (kind, spec) {
        // MCP catalog: a server already in the catalog, by name.
        ("mcp", [server])
            if args.flag("--url").is_none()
                && args.rest.is_empty()
                && !args.has("--env")
                && !args.has("--header")
                && !args.has("--broker") =>
        {
            Item::McpRef(config::McpRef {
                name: (*server).to_owned(),
            })
        }
        ("mcp", [server]) => {
            let server = (*server).to_owned();
            let transport = match args.flag("--url") {
                Some(url) => {
                    let mut headers = BTreeMap::new();
                    for header in args.all("--header") {
                        let (key, value) = pair(header, "--header")?;
                        let value = secretize(&server, &key, value, &mut moved);
                        headers.insert(key, value);
                    }
                    Transport::Remote {
                        url: url.to_owned(),
                        headers,
                    }
                }
                None => {
                    if args.rest.is_empty() {
                        return Err(Failure::Usage(
                            "an MCP server needs `-- COMMAND [ARGS...]` or --url URL".into(),
                        ));
                    }
                    let mut env = BTreeMap::new();
                    for entry in args.all("--env") {
                        let (key, value) = pair(entry, "--env")?;
                        let value = secretize(&server, &key, value, &mut moved);
                        env.insert(key, value);
                    }
                    Transport::Local {
                        command: args.rest.clone(),
                        env,
                        cwd: args.flag("--cwd").map(str::to_owned),
                    }
                }
            };
            // Deadbolt: brokered routes, so the server only ever holds a placeholder.
            let broker = args
                .all("--broker")
                .iter()
                .map(|spec| config::Route::parse(spec).map_err(Failure::failed))
                .collect::<Result<Vec<_>, _>>()?;
            Item::Mcp(McpServer {
                name: server,
                transport,
                disabled: false,
                broker,
            })
        }
        // Deadbolt: its own MCP server, whose tools list secrets and their state, never values.
        ("deadbolt-mcp", []) => Item::Mcp(McpServer {
            name: args.flag("--name").unwrap_or("deadbolt").to_owned(),
            transport: Transport::Local {
                command: vec!["deadbolt".into(), "mcp".into()],
                env: BTreeMap::new(),
                cwd: None,
            },
            disabled: false,
            broker: Vec::new(),
        }),
        ("skill", [dir]) => {
            let dir = PathBuf::from(dir);
            if !dir.join("SKILL.md").is_file() {
                return Err(Failure::failed(format!("{} has no SKILL.md", dir.display())));
            }
            let mut scan = import::Scan::default();
            import::skill_dir(&dir, &mut scan);
            let found = scan
                .found
                .pop()
                .ok_or_else(|| Failure::failed(scan.notes.join("; ")))?;
            let import::Candidate::Skill {
                name: skill,
                description,
                files,
            } = found.candidate
            else {
                return Err(Failure::failed("not a skill"));
            };
            uploads = files;
            portable::skill(
                args.flag("--name").map(str::to_owned).unwrap_or(skill),
                description,
                Vec::new(),
            )
        }
        ("agent", [file]) => {
            let mut scan = import::Scan::default();
            import::agent_path(Path::new(file), &mut scan);
            let found = scan
                .found
                .pop()
                .ok_or_else(|| Failure::failed(format!("{file}: {}", scan.notes.join("; "))))?;
            let import::Candidate::Item(Item::Agent(mut agent)) = found.candidate else {
                return Err(Failure::failed("not an agent"));
            };
            if let Some(name) = args.flag("--name") {
                agent.name = name.to_owned();
            }
            for note in scan.notes {
                println!("{note}");
            }
            Item::Agent(agent)
        }
        ("rule", [file]) => {
            let file = *file;
            let text = if file == "-" {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                    .map_err(|error| Failure::failed(error.to_string()))?;
                text
            } else {
                std::fs::read_to_string(file).map_err(|error| Failure::failed(format!("{file}: {error}")))?
            };
            let rule = match args.flag("--name") {
                Some(name) => name.to_owned(),
                None if file == "-" => return Err(Failure::Usage("a rule from stdin needs --name".into())),
                None => import::item_name(
                    &Path::new(file)
                        .file_stem()
                        .map(|stem| stem.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                ),
            };
            Item::Rule(Rule { name: rule, text })
        }
        ("setting", [assignment]) => {
            let (key, value) = pair(assignment, "setting")?;
            Item::Setting(Setting {
                name: key,
                value: serde_json::Value::String(value),
            })
        }
        _ => {
            return Err(Failure::Usage(format!(
                "add takes `mcp SERVER`, `skill DIR`, `agent FILE`, `rule FILE` or `setting KEY=VALUE`, not {kind} {}",
                spec.join(" ")
            )));
        }
    };
    let reference = item.reference();
    let reply = run_async(async {
        let link = link(args).await?;
        let saved = get(&link, name).await?;
        for (secret, value) in &moved {
            connect::call(
                &link,
                config::Command::SecretSet {
                    name: secret.clone(),
                    value: SecretValue(value.clone()),
                },
            )
            .await?;
        }
        let item = match item {
            Item::Skill(skill) => {
                let files = upload(&link, &uploads).await?;
                portable::skill(skill.name, skill.description, files)
            }
            // MCP catalog: the definition goes in the catalog, the loadout references it.
            Item::Mcp(server) => catalogue(&link, server).await?,
            item => item,
        };
        item.validate().map_err(Failure::failed)?;
        let mut loadout = saved.loadout;
        match loadout
            .items
            .iter_mut()
            .find(|known| known.reference() == reference)
        {
            Some(known) => *known = item,
            None => loadout.items.push(item),
        }
        let reply = connect::call(
            &link,
            config::Command::LoadoutPut {
                loadout,
                expect: Expect::At {
                    revision: saved.revision,
                },
            },
        )
        .await;
        link.close("done");
        reply
    })?;
    if args.json {
        return print_json(&reply);
    }
    for (secret, _) in &moved {
        println!("Stored a value that looked like a secret as secret:{secret}, encrypted on the commander.");
    }
    match reply {
        config::Reply::Changed { rev, .. } => println!("Added {reference} to {name} ({rev})."),
        other => return Err(Failure::failed(format!("the commander answered {other:?}"))),
    }
    Ok(())
}

/// Puts `server` in the commander's MCP catalog and returns the item that references it.
async fn catalogue(link: &Link, server: McpServer) -> Result<Item, Failure> {
    let name = server.name.clone();
    connect::call(
        link,
        config::Command::McpPut {
            server,
            expect: Expect::Any,
        },
    )
    .await?;
    Ok(Item::McpRef(config::McpRef { name }))
}

/// Stores a skill folder's files on the commander.
async fn upload(link: &Link, files: &[import::LocalFile]) -> Result<Vec<SkillFile>, Failure> {
    let mut stored = Vec::new();
    for file in files {
        let bytes = tokio::fs::read(&file.source)
            .await
            .map_err(|error| Failure::failed(format!("{}: {error}", file.source.display())))?;
        let size = bytes.len() as u64;
        let blob = connect::put_blob(link, bytes).await?;
        stored.push(SkillFile {
            path: file.path.clone(),
            blob,
            size,
            executable: file.executable,
        });
    }
    Ok(stored)
}

fn remove(args: &Args, name: &str, wanted: &str) -> Result<(), Failure> {
    let reply = run_async(async {
        let link = link(args).await?;
        let saved = get(&link, name).await?;
        let mut loadout = saved.loadout;
        let matching: Vec<String> = loadout
            .items
            .iter()
            .map(Item::reference)
            .filter(|reference| {
                reference == wanted || reference.split_once(':').is_some_and(|(_, n)| n == wanted)
            })
            .collect();
        let reference = match matching.as_slice() {
            [one] => one.clone(),
            [] => return Err(Failure::failed(format!("{name} has no item {wanted}"))),
            many => {
                return Err(Failure::failed(format!(
                    "{wanted} could be {}; name the kind too",
                    many.join(" or ")
                )));
            }
        };
        loadout.items.retain(|item| item.reference() != reference);
        let reply = connect::call(
            &link,
            config::Command::LoadoutPut {
                loadout,
                expect: Expect::At {
                    revision: saved.revision,
                },
            },
        )
        .await?;
        link.close("done");
        Ok((reference, reply))
    })?;
    if args.json {
        return print_json(&reply.1);
    }
    println!(
        "Removed {} from {name}. Machines drop it as they apply the change.",
        reply.0
    );
    Ok(())
}

// assign, resolve, status, sync

async fn project(link: &Link, wanted: &str) -> Result<ProjectId, Failure> {
    let request = ftll_protocol::ClientRequest::new(
        connect::request_id(),
        ftll_protocol::Request::Command(Command::ProjectList),
    );
    let reply = link
        .request::<_, Reply>(&request)
        .await
        .map_err(|error| Failure::failed(error.to_string()))?;
    let Reply::Projects { projects } = reply else {
        return Err(Failure::failed("the commander didn't list its projects"));
    };
    let path = std::fs::canonicalize(wanted)
        .ok()
        .map(|path| path.display().to_string());
    let matching: Vec<_> = projects
        .iter()
        .filter(|project| {
            project.id.as_str() == wanted
                || project.name == wanted
                || Some(&project.path) == path.as_ref()
                || project
                    .checkouts
                    .iter()
                    .any(|held| Some(&held.path) == path.as_ref())
        })
        .collect();
    match matching.as_slice() {
        [one] => Ok(one.id.clone()),
        [] => Err(Failure::failed(format!(
            "no project is {wanted}; give its id, name or folder"
        ))),
        _ => Err(Failure::failed(format!(
            "more than one project is named {wanted}; give its id"
        ))),
    }
}

async fn scope(args: &Args, link: &Link) -> Result<Scope, Failure> {
    let given = [args.has("--global"), args.has("--project"), args.has("--machine")]
        .iter()
        .filter(|given| **given)
        .count();
    if given > 1 {
        return Err(Failure::Usage(
            "give one of --global, --project or --machine".into(),
        ));
    }
    if let Some(project) = args.flag("--project") {
        return Ok(Scope::Project {
            project: self::project(link, project).await?,
        });
    }
    if let Some(machine) = args.flag("--machine") {
        return Ok(Scope::Machine {
            machine: machine.into(),
        });
    }
    Ok(Scope::Global)
}

fn assign(args: &Args, on: bool, name: &str) -> Result<(), Failure> {
    let (scope, reply) = run_async(async {
        let link = link(args).await?;
        let scope = scope(args, &link).await?;
        let assignment = Assignment {
            loadout: name.to_owned(),
            scope: scope.clone(),
        };
        let command = if on {
            config::Command::Assign { assignment }
        } else {
            config::Command::Unassign { assignment }
        };
        let reply = connect::call(&link, command).await?;
        link.close("done");
        Ok((scope, reply))
    })?;
    if args.json {
        return print_json(&reply);
    }
    match (on, reply) {
        (true, config::Reply::Changed { changed: true, rev }) => {
            println!(
                "Assigned {name} to {scope} ({rev}). Machines it applies to get it now, offline ones when they're back."
            )
        }
        (false, config::Reply::Changed { changed: true, rev }) => {
            println!("Unassigned {name} from {scope} ({rev}). Machines drop what it brought.")
        }
        (_, config::Reply::Changed { changed: false, .. }) => {
            println!("{name} already was assigned to {scope}.")
        }
        (_, other) => return Err(Failure::failed(format!("the commander answered {other:?}"))),
    }
    Ok(())
}

fn resolve(args: &Args) -> Result<(), Failure> {
    let machine = args.flag("--machine").map(Into::into);
    let (reply, project) = run_async(async {
        let link = link(args).await?;
        let project = match args.flag("--project") {
            Some(project) => Some(self::project(&link, project).await?),
            None => None,
        };
        let reply = connect::call(
            &link,
            config::Command::Resolve {
                machine,
                project: project.clone(),
            },
        )
        .await?;
        link.close("done");
        Ok((reply, project))
    })?;
    if args.json {
        return print_json(&reply);
    }
    let config::Reply::Effective { effective } = reply else {
        return Err(Failure::failed(format!("the commander answered {reply:?}")));
    };
    let what = match (args.flag("--machine"), project) {
        (Some(machine), Some(project)) => format!("machine {machine} in project {project}"),
        (Some(machine), None) => format!("machine {machine}"),
        (None, Some(project)) => format!("project {project}"),
        (None, None) => "every machine (global)".into(),
    };
    print_effective(&what, &effective);
    Ok(())
}

fn describe(item: &Item) -> String {
    match item {
        Item::Mcp(server) => match &server.transport {
            Transport::Local { command, .. } => format!("local: {}", command.join(" ")),
            Transport::Remote { url, .. } => format!("remote: {url}"),
            Transport::Executor => "the commander's Executor, through FTLL".into(),
        },
        Item::Skill(skill) => {
            let bytes: u64 = skill.files.iter().map(|file| file.size).sum();
            format!("{} files, {}", skill.files.len(), import::size(bytes))
        }
        Item::Agent(agent) => agent.description.clone().unwrap_or_else(|| match agent.mode {
            AgentMode::Primary => "primary agent".into(),
            _ => "subagent".into(),
        }),
        Item::Rule(rule) => format!("{} lines", rule.text.lines().count()),
        Item::Setting(setting) => setting.value.to_string(),
        Item::McpRef(_) => "from the MCP catalog".into(),
    }
}

fn print_effective(what: &str, effective: &Effective) {
    if effective.items.is_empty() {
        println!("Nothing applies to {what}.");
        return;
    }
    println!("Effective set for {what}:");
    let rows: Vec<Vec<String>> = effective
        .items
        .iter()
        .map(|resolved| {
            let from = if resolved.defined_in == resolved.loadout {
                format!("{} ({})", resolved.loadout, resolved.scope)
            } else {
                format!(
                    "{} via {} ({})",
                    resolved.defined_in, resolved.loadout, resolved.scope
                )
            };
            vec![resolved.item.reference(), from, describe(&resolved.item)]
        })
        .collect();
    table(&["ITEM", "FROM", "WHAT"], &rows);
    for line in &effective.overridden {
        println!("Replaced: {line}.");
    }
    for name in &effective.missing_secrets {
        println!("Missing secret {name}: set it with `ftll secret set {name}`.");
    }
}

fn took(took: &Option<Took>) -> String {
    match took {
        Some(Took::Live) => "live".into(),
        Some(Took::Restarted) => "OpenCode restarted".into(),
        Some(Took::RestartWaiting { runs }) => format!(
            "OpenCode restarts when {runs} run{} end{}",
            if *runs == 1 { "" } else { "s" },
            if *runs == 1 { "s" } else { "" }
        ),
        Some(Took::NoBackend) => "no agent backend".into(),
        None => "-".into(),
    }
}

fn status(args: &Args) -> Result<(), Failure> {
    let reply = ask(args, config::Command::Status)?;
    if args.json {
        return print_json(&reply);
    }
    let config::Reply::Status { rev, machines } = reply else {
        return Err(Failure::failed(format!("the commander answered {reply:?}")));
    };
    if machines.is_empty() {
        println!("Config is at {rev}. No machine has linked to this commander yet.");
        return Ok(());
    }
    println!("Config is at {rev}.");
    let rows: Vec<Vec<String>> = machines.iter().map(status_row).collect();
    table(&["MACHINE", "STATE", "APPLIED", "ITEMS", "NOTE"], &rows);
    Ok(())
}

fn status_row(state: &MachineState) -> Vec<String> {
    let applied = match state.applied {
        Some(applied) if state.in_sync => applied.to_string(),
        Some(applied) => format!("{applied} (wants {})", state.wanted),
        None => format!("none (wants {})", state.wanted),
    };
    let condition = match (state.online, state.in_sync) {
        (_, true) => "in sync",
        (true, false) => "drift",
        (false, false) => "offline, pending",
    };
    let mut note = took(&state.took);
    if !state.in_sync && !state.online {
        note = "converges when it's back".into();
    }
    if let Some(deadbolt) = &state.deadbolt {
        note = format!("{note}; {deadbolt}");
    }
    if let Some(error) = &state.error {
        note = format!("error: {error}");
    }
    vec![
        state.machine.to_string(),
        condition.into(),
        applied,
        kinds(&state.items),
        note,
    ]
}

fn sync(args: &Args) -> Result<(), Failure> {
    let reply = ask(
        args,
        config::Command::Sync {
            machine: args.flag("--machine").map(Into::into),
        },
    )?;
    if args.json {
        return print_json(&reply);
    }
    let config::Reply::Synced { pushed, offline } = reply else {
        return Err(Failure::failed(format!("the commander answered {reply:?}")));
    };
    let names = |machines: &[ftll_protocol::MachineId]| {
        machines
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    };
    if !pushed.is_empty() {
        println!(
            "Pushing the config to {} now. `ftll loadout status` shows when it's applied.",
            names(&pushed)
        );
    }
    if !offline.is_empty() {
        println!(
            "{} {} offline; it gets the config when it's back.",
            names(&offline),
            if offline.len() == 1 { "is" } else { "are" }
        );
    }
    if pushed.is_empty() && offline.is_empty() {
        println!("No machine has linked to this commander yet.");
    }
    Ok(())
}

// import

fn import_command(args: &Args) -> Result<(), Failure> {
    let sources = match args.flag("--from") {
        Some(from) => import::Source::parse(from).ok_or_else(|| {
            Failure::Usage(format!(
                "--from takes claude, opencode, codex, cursor or all, not {from}"
            ))
        })?,
        None => import::Source::ALL.to_vec(),
    };
    let home = match args.flag("--home") {
        Some(home) => PathBuf::from(home),
        None => std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| Failure::failed("set HOME"))?,
    };
    let project = match args.flag("--project-dir") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::current_dir().map_err(|error| Failure::failed(error.to_string()))?,
    };
    let project = project.canonicalize().unwrap_or(project);
    let name = args.flag("--name").unwrap_or("imported").to_owned();
    if !config::is_name(&name) {
        return Err(Failure::Usage(format!("{name:?} can't name a loadout")));
    }
    let env = |name: &str| std::env::var(name).ok();
    let scan = import::scan(&home, &project, &sources, &env);
    if args.json && args.has("--dry-run") {
        let found: Vec<serde_json::Value> = scan
            .found
            .iter()
            .map(|found| {
                serde_json::json!({
                    "source": found.source.name(),
                    "from": found.from,
                    "item": found.candidate.reference(),
                    "detail": found.detail,
                    "secrets": found.secrets.iter().map(|s| serde_json::json!({
                        "name": s.name, "where": s.what, "has_value": s.value.is_some()
                    })).collect::<Vec<_>>(),
                    "deadbolt": found.deadbolt,
                })
            })
            .collect();
        return print_json(&serde_json::json!({ "found": found, "notes": scan.notes }));
    }
    print_scan(&scan, &home, &project, &sources);
    if scan.found.is_empty() {
        return Ok(());
    }
    let secrets: BTreeMap<String, &import::FoundSecret> = scan
        .found
        .iter()
        .flat_map(|found| &found.secrets)
        .map(|secret| (secret.name.clone(), secret))
        .collect();
    let copy = !args.has("--no-secrets");
    if args.has("--dry-run") {
        println!(
            "\nDry run: nothing was written. Without --dry-run, these {} item{} go into the loadout {name} on the \
             commander{}.",
            scan.found.len(),
            if scan.found.len() == 1 { "" } else { "s" },
            if secrets.is_empty() || !copy {
                String::new()
            } else {
                format!(
                    " and {} secret value{} are stored encrypted there",
                    secrets.len(),
                    if secrets.len() == 1 { "" } else { "s" }
                )
            }
        );
        return Ok(());
    }
    if !args.has("--yes")
        && !confirm(
            &format!("\nCopy these into the loadout {name} on the commander?"),
            false,
        )?
    {
        println!("Nothing was written.");
        return Ok(());
    }
    let (rev, stored, unset) = run_async(async {
        let link = link(args).await?;
        let mut stored = Vec::new();
        let mut unset = Vec::new();
        for (secret, found) in &secrets {
            match (&found.value, copy) {
                (Some(value), true) => {
                    connect::call(
                        &link,
                        config::Command::SecretSet {
                            name: secret.clone(),
                            value: SecretValue(value.clone()),
                        },
                    )
                    .await?;
                    stored.push(secret.clone());
                }
                _ => unset.push(secret.clone()),
            }
        }
        let mut items = Vec::new();
        for found in &scan.found {
            items.push(match &found.candidate {
                // MCP catalog
                import::Candidate::Item(Item::Mcp(server)) => catalogue(&link, server.clone()).await?,
                import::Candidate::Item(item) => item.clone(),
                import::Candidate::Skill {
                    name,
                    description,
                    files,
                } => portable::skill(name.clone(), description.clone(), upload(&link, files).await?),
            });
        }
        let existing = match connect::call(&link, config::Command::LoadoutGet { name: name.clone() }).await {
            Ok(config::Reply::Loadout { saved }) => Some(*saved),
            _ => None,
        };
        let (mut loadout, expect) = match existing {
            Some(saved) => (
                saved.loadout,
                Expect::At {
                    revision: saved.revision,
                },
            ),
            None => {
                let mut loadout = Loadout::new(name.clone());
                loadout.description = "Copied from this machine's agent setups by ftll loadout import".into();
                (loadout, Expect::New)
            }
        };
        for item in items {
            let reference = item.reference();
            match loadout
                .items
                .iter_mut()
                .find(|known| known.reference() == reference)
            {
                Some(known) => *known = item,
                None => loadout.items.push(item),
            }
        }
        let reply = connect::call(&link, config::Command::LoadoutPut { loadout, expect }).await?;
        link.close("done");
        let config::Reply::Changed { rev, .. } = reply else {
            return Err(Failure::failed(format!("the commander answered {reply:?}")));
        };
        Ok((rev, stored, unset))
    })?;
    println!(
        "Copied {} item{} into the loadout {name} ({rev}).",
        scan.found.len(),
        if scan.found.len() == 1 { "" } else { "s" }
    );
    if !stored.is_empty() {
        println!("Stored {} encrypted on the commander.", stored.join(", "));
    }
    for name in unset {
        println!("Secret {name} has no value yet: set it with `ftll secret set {name}`.");
    }
    println!("Apply it everywhere with `ftll loadout assign {name} --global`.");
    Ok(())
}

fn print_scan(scan: &import::Scan, home: &Path, project: &Path, sources: &[import::Source]) {
    println!(
        "Looked in {} (home {}, project {}).",
        sources.iter().map(|s| s.name()).collect::<Vec<_>>().join(", "),
        home.display(),
        project.display()
    );
    if scan.found.is_empty() {
        println!("Found nothing to copy.");
    }
    for source in sources {
        let found: Vec<&import::Found> = scan.found.iter().filter(|f| f.source == *source).collect();
        if found.is_empty() {
            continue;
        }
        println!("\n{}:", source.name());
        let rows: Vec<Vec<String>> = found
            .iter()
            .map(|found| {
                vec![
                    found.candidate.reference(),
                    import::tilde(&found.from, home),
                    found.detail.clone(),
                ]
            })
            .collect();
        table(
            &["  ITEM", "FROM", "WHAT"],
            &rows
                .iter()
                .map(|row| {
                    let mut row = row.clone();
                    row[0] = format!("  {}", row[0]);
                    row
                })
                .collect::<Vec<_>>(),
        );
    }
    let secrets: Vec<&import::FoundSecret> = scan.found.iter().flat_map(|found| &found.secrets).collect();
    if !secrets.is_empty() {
        println!("\nValues that look like secrets (shown hidden), kept as references:");
        for secret in secrets {
            let state = match &secret.value {
                Some(value) => format!("value found, {} characters", value.chars().count()),
                None => "no value here: the variable isn't set".into(),
            };
            println!("  secret:{:<32} {} ({state})", secret.name, secret.what);
        }
    }
    let deadbolt: Vec<&String> = scan.found.iter().flat_map(|found| &found.deadbolt).collect();
    if !deadbolt.is_empty() {
        println!("\nKept as deadbolt references (each machine reads them from its own vault):");
        for reference in deadbolt {
            println!("  {reference}");
        }
    }
    if !scan.notes.is_empty() {
        println!("\nNotes:");
        for note in &scan.notes {
            println!("  {note}");
        }
    }
}

// export, apply-dir

fn export(args: &Args, name: &str, dir: &Path) -> Result<(), Failure> {
    let (count, files) = run_async(async {
        let link = link(args).await?;
        let mut saved = get(&link, name).await?;
        // MCP catalog: a folder carries the definitions, so it stands on its own.
        for item in &mut saved.loadout.items {
            if let Item::McpRef(reference) = item {
                let entry = connect::call(
                    &link,
                    config::Command::McpGet {
                        name: reference.name.clone(),
                    },
                )
                .await?;
                let config::Reply::McpServer { entry } = entry else {
                    return Err(Failure::failed(format!("the commander answered {entry:?}")));
                };
                *item = Item::Mcp(entry.server);
            }
        }
        let (yaml, files) = portable::to_folder(&saved.loadout)?;
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|error| Failure::failed(format!("{}: {error}", dir.display())))?;
        tokio::fs::write(dir.join(portable::FILE), yaml)
            .await
            .map_err(|error| Failure::failed(error.to_string()))?;
        for (path, file) in &files {
            let bytes = connect::get_blob(&link, &file.blob).await?;
            let target = dir.join(path);
            if let Some(parent) = target.parent() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|error| Failure::failed(error.to_string()))?;
            }
            tokio::fs::write(&target, bytes)
                .await
                .map_err(|error| Failure::failed(error.to_string()))?;
            #[cfg(unix)]
            if file.executable {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755));
            }
        }
        link.close("done");
        Ok((saved.loadout.items.len(), files.len()))
    })?;
    println!(
        "Wrote {name} ({count} items, {files} skill files) to {}. Secrets stay on the commander as references.",
        dir.display()
    );
    Ok(())
}

fn apply_dir(args: &Args, dir: &Path) -> Result<(), Failure> {
    let (value, uploads) = portable::from_folder(dir)?;
    let (name, rev) = run_async(async {
        let link = link(args).await?;
        let mut stored = Vec::new();
        for (index, files) in uploads {
            let local: Vec<import::LocalFile> = files
                .into_iter()
                .map(|file| import::LocalFile {
                    size: 0,
                    path: file.path,
                    source: file.source,
                    executable: file.executable,
                })
                .collect();
            stored.push((index, upload(&link, &local).await?));
        }
        let mut loadout = portable::finish(value, stored)?;
        // MCP catalog: definitions from the folder go in the catalog, referenced by name.
        for item in &mut loadout.items {
            if let Item::Mcp(server) = item {
                *item = catalogue(&link, server.clone()).await?;
            }
        }
        let name = loadout.name.clone();
        let reply = connect::call(
            &link,
            config::Command::LoadoutPut {
                loadout,
                expect: Expect::Any,
            },
        )
        .await?;
        link.close("done");
        match reply {
            config::Reply::Changed { rev, .. } => Ok((name, rev)),
            other => Err(Failure::failed(format!("the commander answered {other:?}"))),
        }
    })?;
    println!("Applied {} as the loadout {name} ({rev}).", dir.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Args {
        Args::parse(line.split_whitespace().map(str::to_owned).collect()).unwrap()
    }

    #[test]
    fn flags_and_the_command_after_two_dashes_are_kept_apart() {
        let parsed = args("add base mcp github --env A=1 --env B=2 --json -- npx -y --server");
        assert_eq!(parsed.words, ["add", "base", "mcp", "github"]);
        assert_eq!(parsed.all("--env"), ["A=1", "B=2"]);
        assert_eq!(parsed.rest, ["npx", "-y", "--server"]);
        assert!(parsed.json);
        let parsed = args("assign base --global --port 7999");
        assert!(parsed.has("--global"));
        assert_eq!(parsed.target.port, 7999);
        assert!(parsed.only(&["--global"]).is_ok());
        assert!(parsed.only(&[]).is_err());
    }

    #[test]
    fn a_status_row_says_drift_pending_and_errors_plainly() {
        let state = MachineState {
            machine: "laptop".into(),
            online: false,
            wanted: config::Rev(4),
            wanted_hash: "b".into(),
            applied: Some(config::Rev(2)),
            applied_hash: Some("a".into()),
            applied_at: None,
            took: Some(Took::Live),
            deadbolt: None,
            in_sync: false,
            error: None,
            error_at: None,
            items: [(Kind::Mcp, 2)].into(),
        };
        assert_eq!(
            status_row(&state),
            [
                "laptop",
                "offline, pending",
                "r2 (wants r4)",
                "2 mcp",
                "converges when it's back"
            ]
        );
        let waiting = MachineState {
            online: true,
            in_sync: true,
            applied: Some(config::Rev(4)),
            took: Some(Took::RestartWaiting { runs: 1 }),
            ..state
        };
        assert_eq!(status_row(&waiting)[4], "OpenCode restarts when 1 run ends");
    }

    #[test]
    fn values_that_look_like_secrets_move_to_the_secret_store() {
        let mut moved = Vec::new();
        assert_eq!(
            secretize("github", "GITHUB_TOKEN", "ghp_x".into(), &mut moved),
            "secret:GITHUB_GITHUB_TOKEN"
        );
        assert_eq!(secretize("github", "LOG", "debug".into(), &mut moved), "debug");
        assert_eq!(moved, [("GITHUB_GITHUB_TOKEN".to_owned(), "ghp_x".to_owned())]);
    }
}
