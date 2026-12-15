//! Settling 3D scenes (B1, docs/FLEET.md §9.3), as F1 settles device leases: a scene whose thread
//! settled, was archived or deleted, or did nothing for [`IDLE`] while no run went, is saved into
//! the thread's checkout (`.ftll/3d/scene.blend`), rendered once, published to the thread as two
//! artifacts (the `.blend` as a file reference and the render as an image), and shut down.
//!
//! - **Crash boundaries.** The session is shut down only after the save and the publish; a
//!   failure leaves it for the next look. Each publish goes up under a request id made from the
//!   thread and the take, so a look repeated after a crash is answered from the commander's
//!   receipt instead of publishing twice.
//! - **After a restart**, the sessions Baku still holds (`ftll-*`) are looked at too.

use std::sync::Arc;
use std::time::Duration;

use ftll_backend::Backend;
use ftll_protocol::sidebar::Shelf;
use ftll_protocol::tool::ToolCall;
use ftll_protocol::{RequestId, ThreadId, ThreadStatus};
use serde_json::json;

use super::Home;
use super::scene::{self, RENDERS};
use crate::Orchestrator;
use crate::mcp::UplinkSlot;

/// How often scenes are looked at.
pub const LOOK_EVERY: Duration = Duration::from_secs(60);
/// How long a scene may sit unused, its thread not running, before it settles.
pub const IDLE: Duration = Duration::from_secs(30 * 60);
/// How long a publish may take.
const PUBLISH_WAIT: Duration = Duration::from_secs(120);

/// What to do with one scene now.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Keep,
    Settle,
}

/// A scene whose thread is `thread` (`None`: gone), unused for `idle`.
pub fn next(thread: Option<&ftll_protocol::Thread>, idle: Duration) -> Next {
    let Some(thread) = thread else {
        return Next::Settle;
    };
    if matches!(thread.sidebar.shelf, Shelf::Settled | Shelf::Archived) {
        return Next::Settle;
    }
    let working = matches!(
        thread.status,
        ThreadStatus::Running | ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput
    );
    if !working && idle > IDLE {
        Next::Settle
    } else {
        Next::Keep
    }
}

/// Looks at every scene every [`LOOK_EVERY`] while this satellite runs.
pub async fn keep<B: Backend>(orchestrator: Arc<Orchestrator<B>>, uplink: UplinkSlot) {
    let mut tick = tokio::time::interval(LOOK_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut adopted = false;
    loop {
        tick.tick().await;
        let Some(home) = super::home() else { continue };
        if super::program().is_none() {
            continue;
        }
        if !adopted {
            // Scenes Baku kept across a restart of this satellite, by their session names.
            adopted = true;
            for session in scene::listed(home).await {
                if let Some(id) = session.strip_prefix("ftll-") {
                    scene::scenes().adopt(&ThreadId(id.to_owned()));
                }
            }
        }
        look(&orchestrator, &uplink, home).await;
    }
}

async fn look<B: Backend>(orchestrator: &Arc<Orchestrator<B>>, uplink: &UplinkSlot, home: &Home) {
    for open in scene::scenes().all() {
        let id = open.thread.clone();
        let thread = orchestrator
            .read(move |store| store.thread(&id).ok().flatten())
            .await;
        if next(thread.as_ref(), open.idle()) == Next::Keep {
            continue;
        }
        if let Err(why) = settle(orchestrator, uplink, home, &open.thread, thread.is_some()).await {
            tracing::warn!(thread = %open.thread, %why, "a 3D scene couldn't settle yet");
        }
    }
}

/// Saves, renders and publishes `thread`'s scene, then ends it. A thread that is gone has no
/// checkout to save into or thread to publish to: its scene just ends.
pub async fn settle<B: Backend>(
    orchestrator: &Arc<Orchestrator<B>>,
    uplink: &UplinkSlot,
    home: &Home,
    thread: &ThreadId,
    exists: bool,
) -> Result<(), String> {
    if exists {
        let root = orchestrator
            .files_root(&ftll_protocol::files::Scope::Thread(thread.clone()))
            .await
            .map_err(|e| e.message)?;
        let (blend, render) = scene::finish(home, thread, &root).await?;
        publish(orchestrator, uplink, thread, &blend, render.as_deref()).await?;
    }
    scene::end(home, thread).await;
    Ok(())
}

/// Publishes the scene's `.blend` (a file in the checkout) and its render (an image) to `thread`
/// as artifacts, through the commander's artifact tool as if the thread had called it.
pub async fn publish<B: Backend>(
    orchestrator: &Arc<Orchestrator<B>>,
    uplink: &UplinkSlot,
    thread: &ThreadId,
    blend: &str,
    render: Option<&str>,
) -> Result<(), String> {
    let slug = format!("3d-{}", scene::session_name(thread).trim_start_matches("ftll-"));
    let take = scene::scenes()
        .get(thread)
        .and_then(|s| s.stage().borrow().takes.last().map(|t| t.n))
        .unwrap_or(0);
    let model = ToolCall {
        request: RequestId(format!("baku:{slug}:{take}:blend")),
        caller: thread.clone(),
        run: None,
        tool: ftll_mcp::tools::artifact::NAME.into(),
        arguments: json!({
            "action": "publish",
            "slug": slug,
            "title": "3D model",
            "kind": "file_ref",
            "ref_path": blend,
            "note": "The Blender file this thread's agent built with Baku.",
        }),
        upload: None,
        checkout: None,
    };
    said(crate::mcp::forward(uplink, model, PUBLISH_WAIT, PUBLISH_WAIT).await)?;
    if let Some(render) = render {
        let upload = crate::artifacts::upload(orchestrator, uplink, thread, render).await?;
        let image = ToolCall {
            request: RequestId(format!("baku:{slug}:{take}:render")),
            caller: thread.clone(),
            run: None,
            tool: ftll_mcp::tools::artifact::NAME.into(),
            arguments: json!({
                "action": "publish",
                "slug": format!("{slug}-render"),
                "title": "3D model, rendered",
                "kind": "image",
                "path": render,
            }),
            upload: Some(upload),
            checkout: None,
        };
        said(crate::mcp::forward(uplink, image, PUBLISH_WAIT, PUBLISH_WAIT).await)?;
    }
    Ok(())
}

fn said(result: ftll_protocol::tool::ToolResult) -> Result<(), String> {
    if result.error { Err(result.text) } else { Ok(()) }
}

/// Where a settled scene's files go in the checkout.
pub fn files() -> (String, String) {
    (format!("{RENDERS}/scene.blend"), format!("{RENDERS}/scene.png"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_settles_with_its_thread_or_after_idling_but_not_mid_run() {
        assert_eq!(next(None, Duration::ZERO), Next::Settle);
        let mut thread: ftll_protocol::Thread = serde_json::from_value(json!({
            "id": "thr_a", "project": "p", "title": "t", "backend": "scripted",
            "status": "idle", "created_at": 0, "updated_at": 0,
        }))
        .unwrap_or_else(|e| panic!("a thread parses: {e}"));
        assert_eq!(next(Some(&thread), Duration::from_secs(60)), Next::Keep);
        assert_eq!(next(Some(&thread), IDLE + Duration::from_secs(1)), Next::Settle);
        thread.status = ThreadStatus::Running;
        assert_eq!(next(Some(&thread), IDLE * 4), Next::Keep, "never mid-run");
        thread.sidebar.shelf = Shelf::Archived;
        assert_eq!(next(Some(&thread), Duration::ZERO), Next::Settle);
    }
}
