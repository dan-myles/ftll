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
    let repo = &mut s.store.shell.projects[0];
    repo.checkouts = vec![ftll_protocol::placement::Checkout {
        machine: "stapler".into(),
        path: repo.path.clone(),
    }];
    let project = repo.id.clone();
    s.store.git.insert(
        "t-stream".into(),
        ftll_protocol::GitStatus {
            workspace: repo.path.clone(),
            repo: true,
            branch: Some("main".into()),
            ..Default::default()
        },
    );
    s.open_publish(project);
    // A scene has no machine to ask; it shows the answer one gave.
    s.notice = None;
    if let Some(dialog) = &mut s.create.publish {
        dialog.url = url.map(str::to_owned);
        dialog.owners = super::Owners::Known {
            login: Some("dan".into()),
            orgs: vec![],
        };
    }
}

pub fn publish(s: &mut State) {
    publish_with(s, None);
}

pub fn publish_hooks(s: &mut State) {
    publish(s);
    if let Some(dialog) = &mut s.create.publish {
        dialog.hooks = Some(ftll_protocol::git::PushHooks {
            project: "p-ftll".into(),
            thread: None,
            destination: "origin/main".into(),
            names: vec![".git/hooks/pre-push".into()],
            digest: "a".repeat(64),
        });
    }
}

pub fn published(s: &mut State) {
    publish_with(s, Some("https://github.com/dan/ftll"));
}
