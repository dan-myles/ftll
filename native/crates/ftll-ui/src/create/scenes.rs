//! New and publish scenes (N1): New project filled in on a fleet of two, Publish asked and
//! done.

use rune::TextEdit;

use super::NewProject;
use crate::app::State;

pub fn new_project(s: &mut State) {
    crate::scenes::streaming(s);
    crate::scripts::scenes::fleet(s);
    let mut name = TextEdit::new("Weather station");
    name.focused = true;
    s.create.new = Some(NewProject {
        name,
        ..NewProject::default()
    });
}

fn publish_with(s: &mut State, url: Option<&str>) {
    crate::scenes::streaming(s);
    crate::scripts::scenes::fleet(s);
    let project = &mut s.store.shell.projects[0];
    project.checkouts = vec![ftll_protocol::placement::Checkout {
        machine: "studio".into(),
        path: project.path.clone(),
    }];
    let project = project.id.clone();
    s.open_publish(project);
    // A scene has no machine to ask; it shows the answer one gave.
    s.notice = None;
    if let Some(dialog) = &mut s.create.publish {
        dialog.push_branch = Some("main".into());
        dialog.url = url.map(str::to_owned);
        dialog.owners = super::Owners::Known {
            login: Some("dan".into()),
            orgs: vec!["acme".into(), "weather-labs".into()],
        };
    }
}

pub fn publish(s: &mut State) {
    publish_with(s, None);
}

pub fn publish_owners(s: &mut State) {
    publish(s);
    s.create.publish.as_mut().unwrap().choosing_owner = true;
}

pub fn publish_hooks(s: &mut State) {
    publish(s);
    if let Some(dialog) = &mut s.create.publish {
        dialog.hooks = Some(hooks());
    }
}

pub(crate) fn hooks() -> ftll_protocol::git::PushHooks {
    ftll_protocol::git::PushHooks {
        preview: None,
        project: "p-ftll".into(),
        thread: None,
        destination: "origin/main".into(),
        names: vec![".git/hooks/pre-push".into()],
        digest: "a".repeat(64),
    }
}

pub fn published(s: &mut State) {
    publish_with(s, Some("https://github.com/dan/ftll"));
}
