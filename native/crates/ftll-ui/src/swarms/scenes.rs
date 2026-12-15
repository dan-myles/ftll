//! Stand-in scenes for the Swarms screen (B1).

use ftll_client::{Topic, Update};
use ftll_protocol::StreamItem;
use ftll_protocol::hub::Hubs;
use ftll_protocol::swarm::Owner;

use crate::app::State;

/// A repo's own swarm and a named one, a batch running in the repo's.
pub fn list(s: &mut State) {
    crate::captains::scenes::sidebar(s);
    let mut hubs: Hubs = s.store.hubs.clone();
    hubs.batches = vec![crate::captains::swarm::scenes::batch_at(Owner::Project, 1.7)];
    s.apply(Update::Stream {
        topic: Topic::Hub,
        item: StreamItem::Hub(Box::new(hubs)),
    });
    s.open_swarms();
}

/// A named swarm joins the list, a batch starts and finishes, then the user opens New swarm.
pub fn progress(s: &mut State) {
    use crate::motion::{Feed, Step};
    crate::captains::scenes::sidebar(s);
    let update = |hubs| Update::Stream {
        topic: Topic::Hub,
        item: StreamItem::Hub(Box::new(hubs)),
    };
    let mut hubs = s.store.hubs.clone();
    let mut initial = hubs.clone();
    initial.captains.clear();
    s.apply(update(initial));
    s.open_swarms();
    let mut steps = vec![(0.3, Step::update(update(hubs.clone())))];
    for (at, progress) in [(0.95, 0.5), (1.6, 1.7), (2.15, 2.9), (2.7, 4.5)] {
        hubs.batches = vec![crate::captains::swarm::scenes::batch_at(Owner::Project, progress)];
        steps.push((at, Step::update(update(hubs.clone()))));
    }
    steps.push((3.3, Step::Act(State::new_swarm_anywhere)));
    steps.push((4.0, Step::Act(State::close_create)));
    s.motion.play(Feed::new(steps));
}

/// Repos but no swarm yet: what a swarm and a batch are, and New swarm.
pub fn empty(s: &mut State) {
    crate::scenes::projects(s);
    s.open_swarms();
}

/// No repo at all (a new client Mac): adding one is the next step.
pub fn no_repo(s: &mut State) {
    crate::scenes::projects(s);
    s.store.shell.projects.clear();
    s.store.shell.threads.clear();
    s.open_swarms();
}

/// New swarm from the screen: the sheet asks which repo.
pub fn new_swarm(s: &mut State) {
    list(s);
    s.new_swarm_anywhere();
}
