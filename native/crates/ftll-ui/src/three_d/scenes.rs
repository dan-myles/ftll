//! Stand-in scenes for the 3D tab (B1): a thread whose agent built a low-poly lighthouse on a
//! rock in Baku, one edit a take. The frames are Baku's own, rendered by FTLL's viewport camera
//! (`ftll_satellite::baku::scene` tests, `a_lighthouse_takes_shape_one_frame_a_take`).

use crate::thread::scenes::{Script, reply, user};
use ftll_protocol::scene::{Quality, Stage, Take};
use ftll_protocol::{ItemStatus, RunStatus};

use super::Watch;
use crate::app::State;

const TAKES: [&[u8]; 6] = [
    include_bytes!("../../assets/three_d/take-1.png"),
    include_bytes!("../../assets/three_d/take-2.png"),
    include_bytes!("../../assets/three_d/take-3.png"),
    include_bytes!("../../assets/three_d/take-4.png"),
    include_bytes!("../../assets/three_d/take-5.png"),
    include_bytes!("../../assets/three_d/take-6.png"),
];

const SUMMARIES: [&str; 6] = [
    "added Rock",
    "added Tower",
    "added Band0, Band1",
    "added Lamp, Gallery",
    "added Roof",
    "added Sea",
];

/// A take's frame, decoded before the scene goes on, so a scripted scene shows it on the same
/// frame however busy the machine is. The live tab decodes off the UI thread and shows a take
/// once its frame is ready.
fn image(png: &[u8]) -> Option<rune::Image> {
    let (w, h, rgba) = rune::image::png_rgba_bytes(png)?;
    let image = rune::ImageCache::new(std::sync::Arc::new(|| {})).rgba(w, h, rgba);
    image.wait().ok()?;
    Some(image)
}

/// The thread's 3D tab with the first `seen` takes' frames, the agent `busy` or not.
fn lighthouse(s: &mut State, seen: usize, busy: Option<&str>) {
    let (status, response) = if busy.is_some() {
        (
            RunStatus::Running,
            "The tower is in place. I’ll add the lantern and adjust the light.",
        )
    } else {
        (
            RunStatus::Completed,
            "I saved six takes. Drag the view to inspect the island from the water.",
        )
    };
    Script::default()
        .run("r1", status)
        .item(
            "u",
            ItemStatus::Completed,
            user("Build a lighthouse on a rocky island."),
        )
        .item("a", ItemStatus::Completed, reply(response))
        .apply(s, "Model a lighthouse");
    let Some(thread) = s.thread().map(|t| t.thread.id.clone()) else {
        return;
    };
    if let Some(view) = s.store.threads.get_mut(&thread) {
        view.thread.machine = Some("studio".into());
    }
    let mut watch = Watch::new(thread, None);
    watch.stage = Stage {
        name: Some("lighthouse.blend".into()),
        takes: SUMMARIES
            .iter()
            .take(seen)
            .enumerate()
            .map(|(i, summary)| Take {
                n: i as u32 + 1,
                tool: if i == 0 { "open" } else { "run" }.into(),
                summary: (*summary).into(),
                at: crate::scenes::SCENE_EPOCH,
            })
            .collect(),
        busy: busy.map(str::to_owned),
        baku: Some("0.6.1".into()),
    };
    for (i, png) in TAKES.iter().take(seen).enumerate() {
        if let Some(image) = image(png) {
            watch.add(i as u32 + 1, image, Quality::Final);
        }
    }
    super::stand_in(s, watch);
    s.toggle_panel(crate::git::Tab::Scene);
}

/// The lighthouse finished: six takes in the filmstrip, the newest shown.
pub fn built(s: &mut State) {
    lighthouse(s, 6, None);
}

/// Mid-build: the tower up, the agent editing again.
pub fn building(s: &mut State) {
    lighthouse(s, 3, Some("run"));
}

/// Looking back at an earlier take in the filmstrip.
pub fn earlier(s: &mut State) {
    lighthouse(s, 6, None);
    s.scene_pick(4);
}

/// A thread whose agent hasn't built a scene: the tab says how one starts.
pub fn empty(s: &mut State) {
    Script::default()
        .run("r1", RunStatus::Completed)
        .item("u", ItemStatus::Completed, user("Keep the cursor in view when the diff changes."))
        .item("a", ItemStatus::Completed, reply("I found the jump in the split view. The two panes restore their positions separately after a resize."))
        .apply(s, "Port the diff view");
    crate::machines::scenes::with_fleet(s, crate::machines::scenes::fleet());
    if let Some(view) = s.store.threads.get_mut(&"t-stream".into()) {
        view.thread.machine = Some("this-mac".into());
    }
    s.toggle_panel(crate::git::Tab::Scene);
}

/// Motion (A1): the scene growing take by take while you watch: two new takes fading in over the
/// last, a step back to an earlier take and forward, back to live, the camera turned (the hint
/// fades), two more takes, the filmstrip moving along to the newest, and the 3D tab coming back to
/// the strip of tabs.
pub fn motion(s: &mut State) {
    use crate::motion::{Feed, Step};
    building(s);
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(next_take)),
        (1.0, Step::Act(next_take)),
        (1.6, Step::Act(|s| s.scene_pick(3))),
        (2.2, Step::Act(|s| s.scene_step(1))),
        (2.8, Step::Act(|s| s.scene_step(9))),
        (3.4, Step::Act(|s| s.scene_orbit(0, 0.0, 0.0))),
        (3.5, Step::Act(|s| s.scene_orbit(2, 24.0, 0.0))),
        // The sea made the camera pull back: that take cuts in.
        (4.0, Step::Act(next_take_reframed)),
        (4.6, Step::Act(next_take)),
        // The strip of tabs: 3D gone (the panel on Diff), then there the first time the agent
        // uses ftll_3d.
        (5.2, Step::Act(|s| scene_tab(s, false))),
        (5.8, Step::Act(|s| scene_tab(s, true))),
    ]));
}

/// Whether the open thread has a scene, as the transcript says, with the panel on Diff.
pub fn scene_tab(s: &mut State, has: bool) {
    s.git.tab = crate::git::Tab::Diff;
    if let Some(history) = s.three_d.history.as_mut() {
        history.has_scene = has;
    }
}

/// The agent's next edit: its take, and the frame it rendered.
pub fn next_take(s: &mut State) {
    take_next(s, false);
}

/// The agent's next edit, which the camera had to reframe to fit.
pub fn next_take_reframed(s: &mut State) {
    take_next(s, true);
}

fn take_next(s: &mut State, reframed: bool) {
    let Some(watch) = s.three_d.watch.as_mut() else {
        return;
    };
    let n = watch.stage.takes.len() as u32 + 1;
    let summary = SUMMARIES
        .get(n as usize - 1)
        .copied()
        .unwrap_or("moved the camera");
    watch.stage.takes.push(Take {
        n,
        tool: "run".into(),
        summary: summary.into(),
        at: crate::scenes::SCENE_EPOCH,
    });
    // The lighthouse has six renders; later takes reuse the finished one.
    let png = TAKES[(n as usize - 1).min(TAKES.len() - 1)];
    if let Some(image) = image(png) {
        watch.add_framed(n, image, Quality::Final, reframed);
    }
}
