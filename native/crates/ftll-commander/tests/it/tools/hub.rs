use ftll_commander::hub;

/// Hub migration step 3 (Q2): a commander from before it, with usage already recorded, gets totals
/// by project and role equal to summing every run, and runs recorded after it (one twice, as a
/// refeed does) keep them equal.
#[test]
fn usage_totals_backfill_and_follow_every_recorded_run() {
    let dir = tempfile::tempdir().unwrap();
    let before = ftll_store::Subject {
        name: hub::HUB.name,
        steps: &hub::HUB.steps[..2],
        legacy: &[],
    };
    let insert = |conn: &rusqlite::Connection, run: &str, project: &str, role: &str, input: i64| {
        conn.execute(
            "INSERT OR IGNORE INTO hub_usage (run, project, role, input, output, cost, at)
             VALUES (?1, ?2, ?3, ?4, 7, 0.25, 1)",
            rusqlite::params![run, project, role, input],
        )
        .unwrap();
    };
    {
        let store = ftll_store::Store::open(&dir.path().join("commander.sqlite"), &[&before]).unwrap();
        for n in 0..30 {
            insert(
                store.conn(),
                &format!("r{n}"),
                ["p-a", "p-b"][n % 2],
                ["pm", "worker", "dream"][n % 3],
                n as i64,
            );
        }
    }
    let core = ftll_commander::Core::open(dir.path()).unwrap();
    drop(core);
    let conn = rusqlite::Connection::open(dir.path().join("commander.sqlite")).unwrap();
    let totals = |conn: &rusqlite::Connection| -> Vec<(String, String, i64, i64, i64)> {
        conn.prepare("SELECT project, role, runs, input, output FROM hub_usage_totals ORDER BY project, role")
            .unwrap()
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let plain = |conn: &rusqlite::Connection| -> Vec<(String, String, i64, i64, i64)> {
        conn.prepare(
            "SELECT project, role, count(*), sum(input), sum(output) FROM hub_usage
              GROUP BY project, role ORDER BY project, role",
        )
        .unwrap()
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
    };
    assert_eq!(totals(&conn).len(), 6);
    assert_eq!(totals(&conn), plain(&conn), "backfilled");
    for n in 30..45 {
        insert(
            &conn,
            &format!("r{n}"),
            ["p-a", "p-c"][n % 2],
            ["pm", "worker"][n % 2],
            n as i64,
        );
    }
    insert(&conn, "r31", "p-c", "worker", 1_000);
    assert_eq!(
        totals(&conn),
        plain(&conn),
        "kept by the trigger, a run recorded once"
    );
}
