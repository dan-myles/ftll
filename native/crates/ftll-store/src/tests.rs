use super::*;

fn project() -> Project {
    Project {
        id: "p1".into(),
        name: "app".into(),
        path: "/src/app".into(),
        created_at: 1,
        sidebar: Default::default(),
        checkouts: Vec::new(),
        trust: Default::default(),
        git: None,
        remote: None,
        repo: None,
    }
}

#[test]
fn old_projects_default_to_mint_and_recover_the_most_recent_archive_transition() {
    use ftll_protocol::sidebar::ProjectColor;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    {
        let store = Store::open(&path, &[]).unwrap();
        let conn = store.conn();
        let mut old = serde_json::to_value(project()).unwrap();
        old["sidebar"].as_object_mut().unwrap().remove("color");
        let added = serde_json::json!({"event":"project.added","project":old});
        conn.execute(
            "INSERT INTO events (at, shell, json) VALUES (1, 1, ?1)",
            [added.to_string()],
        )
        .unwrap();
        for (at, archived) in [(10, true), (20, false), (30, true), (40, true)] {
            old["sidebar"]["archived"] = archived.into();
            old["sidebar"]["pinned"] = (at == 40).into();
            let change = serde_json::json!({"event":"project.updated","project":old});
            conn.execute(
                "INSERT INTO events (at, shell, json) VALUES (?1, 1, ?2)",
                params![at, change.to_string()],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO projects (id, path, json) VALUES ('p1', '/src/app', ?1)",
            [old.to_string()],
        )
        .unwrap();
        conn.execute("UPDATE schema_versions SET version=6 WHERE subject='log'", [])
            .unwrap();
    }
    let store = Store::open(&path, &[]).unwrap();
    let sidebar = store.project(&"p1".into()).unwrap().unwrap().sidebar;
    assert_eq!(sidebar.color, ProjectColor::Mint);
    assert_eq!(sidebar.archived_at, Some(30));
    assert!(sidebar.pinned && sidebar.archived);
    let mut mirror = Store::open_mirror_in_memory(&"old".into()).unwrap();
    let mut batch = mirror.begin().unwrap();
    for record in store.events_after(Seq(0), None).unwrap() {
        batch.mirror(record).unwrap();
    }
    batch.commit().unwrap();
    assert_eq!(mirror.project(&"p1".into()).unwrap().unwrap().sidebar, sidebar);
}
