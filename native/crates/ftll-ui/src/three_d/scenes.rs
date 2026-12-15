//! Stand-in scenes for the 3D tab (B1): a thread whose agent built a low-poly lighthouse on a
//! rock in Baku, one edit a take. The frames are Baku's own, rendered by FTLL's viewport camera
//! (`ftll_satellite::baku::scene` tests, `a_lighthouse_takes_shape_one_frame_a_take`).

use ftll_protocol::scene::{Quality, Stage, Take};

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

const SUMMARIES: [&str; 7] = [
    "opened the scene",
    "added Rock",
    "added Tower",
    "added Band0, Band1",
    "added Lamp, Gallery",
    "added Roof",
    "added Sea",
];

fn image(png: &[u8]) -> Option<rune::Image> {
    let (w, h, rgba) = rune::image::png_rgba_bytes(png)?;
    Some(rune::ImageCache::new(std::sync::Arc::new(|| {})).rgba(w, h, rgba))
}

/// The thread's 3D tab with the first `seen` takes' frames, the agent `busy` or not.
fn lighthouse(s: &mut State, seen: usize, busy: Option<&str>) {
    crate::scenes::streaming(s);
    let Some(thread) = s.thread().map(|t| t.thread.id.clone()) else {
        return;
    };
    let mut watch = Watch::new(thread, None);
    watch.stage = Stage {
        takes: SUMMARIES
            .iter()
            .take(seen + 1)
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
            watch.add(i as u32 + 2, image, Quality::Final);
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
    s.scene_pick(3);
}

/// A thread whose agent hasn't built a scene: the tab says how one starts.
pub fn empty(s: &mut State) {
    crate::scenes::streaming(s);
    if let Some(thread) = s.thread().map(|t| t.thread.id.clone()) {
        super::stand_in(s, Watch::new(thread, None));
        s.three_d.watch = None;
    }
    s.toggle_panel(crate::git::Tab::Scene);
}
