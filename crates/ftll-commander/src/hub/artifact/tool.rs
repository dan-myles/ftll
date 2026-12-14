//! The two ways into a swarm's artifacts: the `project_artifact` tool, for the agents of a
//! project whose swarm is on (the caller, its role and its machine come from the link, and an
//! uploaded file from its satellite), and the `artifact.*` commands, for a person in a client
//! (every change signed [`Actor::User`]).

use std::sync::Arc;

use ftll_mcp::tools::artifact::{Action, NAME, Publish, USAGE};
use ftll_mcp::tools::parse;
use ftll_protocol::hub::artifact::{self as wire, Command, Kind, Reference, Reply};
use ftll_protocol::hub::memory::Actor;
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{ErrorCode, ProjectId, RequestId, RpcError, ThreadId};
use serde_json::json;

use super::{Body, Change, Outcome, Refused, Signed};
use crate::blobs::Blobs;
use crate::core::Core;
use crate::hub::{load, pm_project};
use crate::server::Commander;
use crate::tools::{BoxFuture, Ctx, Done, Handler};

pub struct ArtifactTool;

/// The commander's blob store, where bodies are.
pub fn blobs(commander: &Commander) -> Blobs {
    commander.loadouts().blobs().clone()
}

/// The caller's role in its project, when that project's swarm is on.
fn role(core: &Core, project: &ProjectId, thread: &ThreadId) -> Result<Actor, Refused> {
    let on = load(core.conn(), project)?.is_some_and(|row| row.enabled);
    if !on {
        return Err(Refused::new(
            ErrorCode::Conflict,
            "This project has no swarm on, so it has no artifacts to use.",
        ));
    }
    Ok(if pm_project(core.conn(), thread)?.as_ref() == Some(project) {
        Actor::Pm
    } else {
        Actor::Worker
    })
}

fn refused(refused: Refused) -> Done {
    Done::fresh(ToolResult::error(refused.message))
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, Refused> + Send + 'static,
) -> Result<T, Refused> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|error| Refused::new(ErrorCode::Internal, error.to_string()))?
}

/// Lines `from` (from 1) to `from + limit` of `text`, saying where they are.
fn page(text: &str, from: u32, limit: u32) -> serde_json::Value {
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    let start = (from.max(1) as usize - 1).min(total);
    let end = (start + limit.clamp(1, wire::READ_MAX) as usize).min(total);
    let mut shown = lines[start..end].join("\n");
    // A page fits in a tool result, whatever its lines.
    let room = ftll_protocol::tool::MAX_RESULT - 8 * 1024;
    let mut cut = false;
    if shown.len() > room {
        let mut at = room;
        while !shown.is_char_boundary(at) {
            at -= 1;
        }
        shown.truncate(at);
        cut = true;
    }
    json!({
        "lines": format!("{}-{} of {total}", start + 1, end),
        "more": end < total || cut,
        "text": shown,
    })
}

/// What a `publish` call's body is: checked, stored, and described.
async fn body(ctx: &Ctx, existing: Option<Kind>, publish: Publish) -> Result<Body, Refused> {
    let kind = match publish.kind.as_deref() {
        Some(text) => Kind::parse(text).ok_or_else(|| {
            Refused::bad(format!(
                "`{text}` isn't a kind. Use markdown, html, json, image, code_ref or file_ref."
            ))
        })?,
        None => existing.unwrap_or(Kind::Markdown),
    };
    let blobs = blobs(&ctx.commander);
    let (blob, size, mime, reference) = match kind {
        Kind::CodeRef | Kind::FileRef => {
            let path = publish
                .ref_path
                .ok_or_else(|| Refused::bad(format!("A {} needs `ref_path`.", kind.name())))?;
            wire::check_ref_path(&path).map_err(Refused::bad)?;
            if let (Some(line), Some(end)) = (publish.line, publish.end_line)
                && end < line
            {
                return Err(Refused::bad("`end_line` comes before `line`."));
            }
            let reference = Reference {
                path,
                line: (kind == Kind::CodeRef).then_some(publish.line).flatten(),
                end_line: (kind == Kind::CodeRef).then_some(publish.end_line).flatten(),
                snippet: if kind == Kind::CodeRef {
                    publish.content.unwrap_or_default()
                } else {
                    String::new()
                },
                thread: ctx.caller.id().clone(),
                machine: ctx.caller.machine.clone(),
            };
            let bytes = serde_json::to_vec_pretty(&reference)?;
            let (blob, size, mime) = blocking(move || super::prepare(&blobs, kind, &bytes)).await?;
            (blob, size, mime, Some(reference))
        }
        _ => match (&publish.path, &publish.content, &ctx.upload) {
            (Some(path), _, Some(upload)) if upload.path == *path => {
                let upload = upload.clone();
                let (blob, size) = (upload.blob.clone(), upload.size);
                let mime = blocking(move || stored(&blobs, kind, &upload)).await?;
                (blob, size, mime, None)
            }
            (Some(_), _, _) => {
                return Err(Refused::bad(
                    "The file at `path` didn't reach FTLL's commander: the machine this thread runs on may run an \
                     older FTLL. Pass the body as `content` instead.",
                ));
            }
            (None, Some(content), _) => {
                if content.len() > wire::MAX_INLINE {
                    return Err(Refused::bad(format!(
                        "`content` is {} bytes; inline content is at most {}. Write it to a file in your checkout and \
                         publish it with `path`.",
                        content.len(),
                        wire::MAX_INLINE
                    )));
                }
                let bytes = content.clone().into_bytes();
                let (blob, size, mime) = blocking(move || super::prepare(&blobs, kind, &bytes)).await?;
                (blob, size, mime, None)
            }
            (None, None, _) => {
                return Err(Refused::bad(
                    "Give the body as `content`, or as `path`, a file in your checkout.",
                ));
            }
        },
    };
    Ok(Body {
        slug: publish.slug,
        title: publish.title,
        kind,
        blob,
        size,
        mime,
        note: publish.note.unwrap_or_default().trim().to_owned(),
        tags: publish.tags,
        reference,
    })
}

/// Checks an uploaded blob as `kind`, reading no more of it than that needs. Blocking.
fn stored(blobs: &Blobs, kind: Kind, upload: &ftll_protocol::tool::Upload) -> Result<String, Refused> {
    use std::io::Read;
    let path = blobs.path(&upload.blob);
    let file = std::fs::File::open(&path).map_err(|_| {
        Refused::new(
            ErrorCode::NotFound,
            "The uploaded file isn't on FTLL's commander. Publish it again.",
        )
    })?;
    let size = file.metadata().map(|m| m.len()).unwrap_or_default();
    if size != upload.size {
        return Err(Refused::new(
            ErrorCode::Internal,
            "the upload's size doesn't match",
        ));
    }
    if size > kind.max_size() {
        return Err(Refused::bad(format!(
            "`{}` is {size} bytes; a {} artifact is at most {} bytes.",
            upload.path,
            kind.name(),
            kind.max_size()
        )));
    }
    let mut bytes = Vec::new();
    let take = if kind == Kind::Image { 64 } else { kind.max_size() };
    file.take(take)
        .read_to_end(&mut bytes)
        .map_err(|error| Refused::new(ErrorCode::Internal, error.to_string()))?;
    if kind == Kind::Image {
        return wire::image_mime(&bytes)
            .map(str::to_owned)
            .ok_or_else(|| Refused::bad(format!("`{}` isn't a PNG, JPEG, GIF or WebP image.", upload.path)));
    }
    super::check_body(kind, &bytes)
}

impl Handler for ArtifactTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: serde_json::Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            let action = match parse::<Action>(&arguments, USAGE) {
                Ok(action) => action,
                Err(result) => return result.into(),
            };
            let change = match action {
                Action::List { archived } => {
                    return read(ctx, move |core, project| {
                        let artifacts = super::list(core.conn(), project, archived)?;
                        Ok(ToolResult::json(&json!({
                            "artifacts": artifacts.iter().map(|a| json!({
                                "slug": a.slug,
                                "title": a.title,
                                "kind": a.kind,
                                "version": a.version,
                                "tags": a.tags,
                                "pinned": a.pinned,
                                "open_comments": a.open_comments,
                            })).collect::<Vec<_>>(),
                        })))
                    })
                    .await;
                }
                Action::Read {
                    slug,
                    version,
                    line,
                    limit,
                } => return read_one(ctx, slug, version, line, limit).await,
                // H1: the Artifact Studio's store, as the agent.
                Action::StoreRead { slug } => {
                    return read(ctx, move |core, project| {
                        let (revision, entries) = super::kv::read(core.conn(), project, &slug)?;
                        Ok(ToolResult::json(
                            &json!({ "slug": slug, "revision": revision, "store": entries }),
                        ))
                    })
                    .await;
                }
                Action::StoreWrite { slug, key, value } => {
                    let (project, thread) = (ctx.caller.project().clone(), ctx.caller.id().clone());
                    let done = ctx
                        .commander
                        .with(move |inner| {
                            let core = &inner.core;
                            role(core, &project, &thread)?;
                            let set = wire::KvSet { key, value };
                            super::kv::write(core, &project, &slug, set, ftll_store::now())
                                .map(|store| (slug, store))
                        })
                        .await;
                    return match done {
                        Ok((slug, ((revision, entries), changed))) => {
                            if changed {
                                ctx.commander.hub_signal().bump();
                            }
                            Done::fresh(ToolResult::json(
                                &json!({ "slug": slug, "revision": revision, "store": entries }),
                            ))
                        }
                        Err(error) => refused(error),
                    };
                }
                Action::History { slug } => {
                    return read(ctx, move |core, project| {
                        let versions = super::history(core.conn(), project, &slug)?;
                        Ok(ToolResult::json(&json!({ "slug": slug, "versions": versions })))
                    })
                    .await;
                }
                Action::Publish(publish) => {
                    if let Err(error) = wire::check_slug(&publish.slug) {
                        return refused(Refused::bad(error));
                    }
                    let (project, slug) = (ctx.caller.project().clone(), publish.slug.clone());
                    let existing = ctx
                        .commander
                        .read(move |core| super::artifact(core.conn(), &project, &slug))
                        .await
                        .ok()
                        .flatten()
                        .map(|a| a.kind);
                    match body(ctx, existing, publish).await {
                        Ok(body) => Change::Publish(body),
                        Err(error) => return refused(error),
                    }
                }
                Action::Pin { slug } => Change::Pin { slug, pinned: true },
                Action::Unpin { slug } => Change::Pin { slug, pinned: false },
                Action::Archive { slug } => Change::Archive { slug, archived: true },
                Action::Restore { slug } => Change::Archive {
                    slug,
                    archived: false,
                },
                Action::Tag { slug, tags } => Change::Tag { slug, tags },
                Action::Comment {
                    slug,
                    text,
                    version,
                    quote,
                    occurrence,
                    reply_to,
                    for_user,
                } => Change::Comment {
                    slug,
                    version,
                    anchor: Action::anchor(quote, occurrence),
                    text,
                    parent: reply_to,
                    for_user,
                },
                Action::Resolve {
                    slug,
                    comment,
                    resolved,
                } => Change::Resolve {
                    slug,
                    comment,
                    resolved: resolved.unwrap_or(true),
                },
            };
            let asks = matches!(change, Change::Comment { for_user: true, .. });
            let (project, thread, machine, request) = (
                ctx.caller.project().clone(),
                ctx.caller.id().clone(),
                ctx.caller.machine.clone(),
                ctx.request.clone(),
            );
            let done = ctx
                .commander
                .with(move |inner| {
                    let core = &inner.core;
                    let actor = role(core, &project, &thread)?;
                    let signed = Signed {
                        project: &project,
                        actor,
                        thread: Some(&thread),
                        machine: Some(&machine),
                        request: request.as_str(),
                        now: ftll_store::now(),
                    };
                    super::apply(core, &signed, change)
                })
                .await;
            match done {
                Ok(outcome) => {
                    ctx.commander.hub_signal().bump();
                    if asks {
                        ctx.commander.queue_signal().bump();
                    }
                    Done::kept(ToolResult::json(&match outcome {
                        Outcome::Published {
                            slug,
                            version,
                            unchanged,
                        } => json!({
                            "slug": slug,
                            "version": version,
                            "unchanged": unchanged,
                            "note": if unchanged {
                                "Nothing changed: this is its newest version already."
                            } else {
                                "Published. The user sees it in the swarm's Artifacts tab."
                            },
                        }),
                        Outcome::Changed { slug } => json!({ "slug": slug, "done": true }),
                        Outcome::Commented { slug, comment } => json!({ "slug": slug, "comment": comment }),
                    }))
                }
                Err(error) => refused(error),
            }
        })
    }
}

/// Runs a read for the caller's project, once its swarm is on.
async fn read(
    ctx: &Ctx,
    f: impl FnOnce(&Core, &ProjectId) -> Result<ToolResult, Refused> + Send + 'static,
) -> Done {
    let project = ctx.caller.project().clone();
    let thread = ctx.caller.id().clone();
    let result = ctx
        .commander
        .read(move |core| {
            role(core, &project, &thread)?;
            f(core, &project)
        })
        .await;
    match result {
        Ok(result) => Done::fresh(result),
        Err(error) => refused(error),
    }
}

/// An artifact's version, a page of its text, and its comments there, for an agent.
async fn read_one(
    ctx: &Ctx,
    slug: String,
    version: Option<u64>,
    line: Option<u32>,
    limit: Option<u32>,
) -> Done {
    let found = {
        let project = ctx.caller.project().clone();
        let thread = ctx.caller.id().clone();
        ctx.commander
            .read(move |core| {
                role(core, &project, &thread)?;
                let conn = core.conn();
                let artifact =
                    super::artifact(conn, &project, &slug)?.ok_or_else(|| Refused::missing(&slug))?;
                let shown = super::version(conn, &project, &slug, version)?;
                let comments = super::comments(conn, &project, &slug)?;
                Ok((artifact, shown, comments))
            })
            .await
    };
    let (artifact, shown, mut comments) = match found {
        Ok(found) => found,
        Err(error) => return refused(error),
    };
    let blobs = blobs(&ctx.commander);
    let at = shown.clone();
    let text = match blocking(move || super::body_text(&blobs, &at)).await {
        Ok(text) => text,
        Err(error) => return refused(error),
    };
    super::anchor(&mut comments, shown.kind, text.as_deref());
    let body = match (&text, shown.kind) {
        (_, Kind::Image) => json!({ "image": shown.mime, "bytes": shown.size }),
        (Some(text), _) => page(text, line.unwrap_or(1), limit.unwrap_or(wire::READ_LINES)),
        (None, _) => json!(null),
    };
    Done::fresh(ToolResult::json(&json!({
        "slug": artifact.slug,
        "title": shown.title,
        "kind": shown.kind,
        "version": shown.version,
        "newest": artifact.version,
        "note": shown.note,
        "reference": shown.reference,
        "body": body,
        "comments": comments.iter().map(|c| json!({
            "id": c.id,
            "reply_to": c.parent,
            "by": c.actor,
            "text": c.text,
            "quote": match &c.anchor { wire::Anchor::Text { quote, .. } => Some(quote), _ => None },
            "outdated": c.outdated,
            "resolved": c.resolved,
            "for_user": c.for_user,
        })).collect::<Vec<_>>(),
    })))
}

/// Answers a client's `artifact.*` command, as the user.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
) -> Result<ftll_protocol::Reply, RpcError> {
    let project = command.project().clone();
    let known = {
        let project = project.clone();
        commander.read(move |core| core.project(&project)).await
    };
    if known
        .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?
        .is_none()
    {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("no such project {project}"),
        ));
    }
    match command {
        Command::Share {
            slug, version, share, ..
        } => {
            return super::share::command(commander, id, project, slug, version, share).await;
        }
        Command::Preview {
            slug,
            version,
            dark,
            width,
            ..
        } => return super::page::preview(commander, project, slug, version, dark, width).await,
        Command::Open {
            slug, version, dark, ..
        } => return super::page::open(commander, project, slug, version, dark).await,
        // H1: the Artifact Studio's store, read or written as the user.
        Command::Kv { slug, set, .. } => {
            let (p, s) = (project.clone(), slug.clone());
            let ((revision, entries), changed) = match set {
                None => (
                    commander
                        .read(move |core| super::kv::read(core.conn(), &p, &s))
                        .await?,
                    false,
                ),
                Some(set) => {
                    commander
                        .with(move |inner| super::kv::write(&inner.core, &p, &s, set, ftll_store::now()))
                        .await?
                }
            };
            if changed {
                commander.hub_signal().bump();
            }
            return Ok(ftll_protocol::Reply::Artifact(Reply::Kv {
                project,
                slug,
                revision,
                entries,
            }));
        }
        Command::Read { slug, version, .. } => {
            let found = {
                let (project, slug) = (project.clone(), slug.clone());
                commander
                    .read(move |core| -> Result<_, Refused> {
                        let conn = core.conn();
                        let artifact =
                            super::artifact(conn, &project, &slug)?.ok_or_else(|| Refused::missing(&slug))?;
                        let shown = super::version(conn, &project, &slug, version)?;
                        // S5: the Board tasks that link it.
                        let tasks = crate::hub::board::linking(conn, &project, &slug)?;
                        Ok((artifact, shown, super::comments(conn, &project, &slug)?, tasks))
                    })
                    .await?
            };
            let (artifact, shown, mut comments, tasks) = found;
            let blobs = blobs(commander);
            let at = shown.clone();
            let text = blocking(move || super::body_text(&blobs, &at)).await?;
            super::anchor(&mut comments, shown.kind, text.as_deref());
            return Ok(ftll_protocol::Reply::Artifact(Reply::Artifact {
                project,
                artifact,
                version: shown,
                text,
                comments,
                tasks,
            }));
        }
        _ => {}
    }
    let changes = command.changes();
    let reply = commander
        .with(move |inner| -> Result<Reply, Refused> {
            let core = &inner.core;
            let signed = Signed {
                project: &project,
                actor: Actor::User,
                thread: None,
                machine: None,
                request: id.as_str(),
                now: ftll_store::now(),
            };
            let conn = core.conn();
            let changed = |outcome: Outcome| match outcome {
                Outcome::Commented { slug, comment } => Reply::Commented {
                    project: project.clone(),
                    slug,
                    comment,
                },
                Outcome::Changed { slug } | Outcome::Published { slug, .. } => Reply::Changed {
                    project: project.clone(),
                    slug,
                },
            };
            match command {
                Command::List { archived, .. } => Ok(Reply::Listing {
                    project: project.clone(),
                    summary: super::summary(conn, &project)?,
                    artifacts: super::list(conn, &project, archived)?,
                }),
                Command::History { slug, .. } => Ok(Reply::History {
                    project: project.clone(),
                    versions: super::history(conn, &project, &slug)?,
                    slug,
                }),
                Command::Pin { slug, pinned, .. } => {
                    super::apply(core, &signed, Change::Pin { slug, pinned }).map(changed)
                }
                Command::Archive { slug, archived, .. } => {
                    super::apply(core, &signed, Change::Archive { slug, archived }).map(changed)
                }
                Command::Tag { slug, tags, .. } => {
                    super::apply(core, &signed, Change::Tag { slug, tags }).map(changed)
                }
                Command::Comment {
                    slug,
                    version,
                    anchor,
                    text,
                    parent,
                    ..
                } => super::apply(
                    core,
                    &signed,
                    Change::Comment {
                        slug,
                        version: Some(version),
                        anchor,
                        text,
                        parent,
                        for_user: false,
                    },
                )
                .map(changed),
                Command::Resolve {
                    slug,
                    comment,
                    resolved,
                    ..
                } => super::apply(
                    core,
                    &signed,
                    Change::Resolve {
                        slug,
                        comment,
                        resolved,
                    },
                )
                .map(changed),
                Command::Share { .. }
                | Command::Read { .. }
                | Command::Preview { .. }
                | Command::Open { .. }
                | Command::Kv { .. } => {
                    unreachable!("answered above")
                }
            }
        })
        .await?;
    if changes {
        commander.hub_signal().bump();
        // A comment the user answered or resolved may leave the Inbox.
        commander.queue_signal().bump();
    }
    Ok(ftll_protocol::Reply::Artifact(reply))
}
