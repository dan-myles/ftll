//! Aggregate only the indexed spending rows, on separate read-only mirror connections.

use super::store;
use crate::Commander;
use ftll_protocol::{
    Millis, RpcError,
    settings::{Level, Reply},
    usage::{Day, PRICES, Price, Spending},
};
use jiff::{Timestamp, tz::TimeZone};
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) async fn report(commander: &Arc<Commander>, days: u8) -> Result<Reply, RpcError> {
    if !matches!(days, 1 | 7 | 30 | 90) {
        return Err(RpcError::bad_request("Choose 1, 7, 30 or 90 days."));
    }
    let (paths, values) = commander
        .read(|core| (core.mirror_paths(), store::load(core.conn())))
        .await;
    let prices: Vec<Price> = values
        .map_err(RpcError::internal)?
        .get(PRICES, &Level::Global)
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(RpcError::internal)?
        .unwrap_or_default();
    tokio::task::spawn_blocking(move || {
        let end = ftll_store::now();
        let mut dates = calendar(days, end, TimeZone::system())?;
        let models = query(paths, &mut dates, end, &prices)?;
        let daily = dates.into_iter().map(|(_, day)| day).collect();
        Ok(Reply::Usage { days, models, daily })
    })
    .await
    .map_err(RpcError::internal)?
}

fn calendar(days: u8, end: Millis, zone: TimeZone) -> Result<Vec<(Millis, Day)>, RpcError> {
    let mut date = Timestamp::from_millisecond(end)
        .map_err(RpcError::internal)?
        .to_zoned(zone.clone())
        .date();
    let mut dates = Vec::with_capacity(days.into());
    for _ in 0..days {
        let start = date
            .to_zoned(zone.clone())
            .map_err(RpcError::internal)?
            .timestamp()
            .as_millisecond();
        dates.push((
            start,
            Day {
                date: date.to_string(),
                input: 0,
                output: 0,
            },
        ));
        date = date.yesterday().map_err(RpcError::internal)?;
    }
    dates.reverse();
    Ok(dates)
}

fn query(
    paths: Vec<PathBuf>,
    dates: &mut [(Millis, Day)],
    end: Millis,
    prices: &[Price],
) -> Result<Vec<Spending>, RpcError> {
    let mut results = BTreeMap::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    for path in paths {
        if Instant::now() > deadline {
            return Err(RpcError::bad_request(
                "Reading usage took too long. Try a shorter period.",
            ));
        }
        let mut conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(RpcError::internal)?;
        conn.busy_timeout(Duration::from_millis(250))
            .map_err(RpcError::internal)?;
        conn.progress_handler(2000, Some(move || Instant::now() > deadline));
        // Keep one snapshot while walking the indexed ranges, even if a mirror updates mid-report.
        let tx = conn.transaction().map_err(RpcError::internal)?;
        let mut statement = tx.prepare(
            "SELECT model, count(*), sum(json_extract(usage,'$.input')), sum(json_extract(usage,'$.output')),
              sum(json_extract(usage,'$.reasoning')), sum(json_extract(usage,'$.cache_read')),
              sum(json_extract(usage,'$.cache_write')), sum(json_extract(usage,'$.cost'))
             FROM usage_by_run WHERE ended BETWEEN ?1 AND ?2 AND usage IS NOT NULL GROUP BY model LIMIT 257",
        ).map_err(RpcError::internal)?;
        let mut through = end;
        for (start, day) in dates.iter_mut().rev() {
            let mut rows = statement.query([*start, through]).map_err(RpcError::internal)?;
            through = *start - 1;
            while let Some(row) = rows.next().map_err(RpcError::internal)? {
                let model: Option<String> = row.get(0).map_err(RpcError::internal)?;
                if model.as_ref().is_some_and(|m| m.len() > 256) {
                    return Err(RpcError::bad_request("A reported model name is too long."));
                }
                let entry = results.entry(model.clone()).or_insert_with(|| Spending {
                    model,
                    ..Spending::default()
                });
                let get = |i| row.get::<_, u64>(i).map_err(RpcError::internal);
                entry.runs = entry.runs.saturating_add(get(1)?);
                let u = &mut entry.usage;
                let (input, output, reasoning) = (get(2)?, get(3)?, get(4)?);
                day.input = day.input.saturating_add(input);
                day.output = day.output.saturating_add(output).saturating_add(reasoning);
                u.input = u.input.saturating_add(input);
                u.output = u.output.saturating_add(output);
                u.reasoning = u.reasoning.saturating_add(reasoning);
                u.cache_read = u.cache_read.saturating_add(get(5)?);
                u.cache_write = u.cache_write.saturating_add(get(6)?);
                u.cost += row.get::<_, f64>(7).map_err(RpcError::internal)?;
                if results.len() > 256 {
                    return Err(RpcError::bad_request(
                        "More than 256 models. Try a shorter period.",
                    ));
                }
            }
        }
    }
    let mut models: Vec<_> = results.into_values().collect();
    for m in &mut models {
        m.apply(prices);
    }
    models.sort_by(|a, b| b.cost.total_cmp(&a.cost));
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftll_protocol::TokenUsage;

    #[test]
    fn pricing_combines_mirrors_before_applying_the_override_and_keeps_reported_cost() {
        let root = tempfile::tempdir().unwrap();
        let mut paths = Vec::new();
        for i in 0..2 {
            let path = root.path().join(i.to_string());
            let db = ftll_store::Store::open(&path, &[]).unwrap();
            let usage = serde_json::to_string(&TokenUsage {
                input: 500_000,
                output: 200_000,
                reasoning: 50_000,
                cache_read: 250_000,
                cache_write: 10_000,
                cost: 3.0,
            })
            .unwrap();
            db.conn()
                .execute(
                    "INSERT INTO usage_by_run (run,model,usage,ended) VALUES
                 ('inside','test/model',?1,100),('unknown',NULL,?1,200),
                 ('early','test/model',?1,99),('busy','test/model',?1,NULL)",
                    [usage],
                )
                .unwrap();
            paths.push(path);
        }
        let price = Price {
            model: "test/model".into(),
            input: 2.0,
            output: 12.0,
            cache_read: 1.0,
            cache_write: 5.0,
        };
        let mut dates = [(
            100,
            Day {
                date: "1970-01-01".into(),
                input: 0,
                output: 0,
            },
        )];
        let rows = query(paths, &mut dates, 200, &[price]).unwrap();
        assert_eq!((dates[0].1.input, dates[0].1.output), (2_000_000, 1_000_000));
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].runs, rows[0].usage.cost, rows[0].cost), (2, 6.0, 8.6));
        assert!(rows[0].custom);
        assert_eq!(
            (rows[1].model.as_ref(), rows[1].cost, rows[1].custom),
            (None, 6.0, false)
        );
    }

    #[test]
    fn completion_dates_follow_the_construct_through_both_clock_changes() {
        let zone = TimeZone::get("America/Chicago").unwrap();
        let ms = |s: &str| s.parse::<Timestamp>().unwrap().as_millisecond();
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("mirror");
        let db = ftll_store::Store::open(&path, &[]).unwrap();
        let report = |at: &str| {
            let end = ms(at);
            let mut dates = calendar(3, end, zone.clone()).unwrap();
            let models = query(vec![path.clone()], &mut dates, end, &[]).unwrap();
            let days = dates
                .into_iter()
                .map(|(_, d)| (d.date, d.input))
                .collect::<Vec<_>>();
            (models, days)
        };
        let spring = "2026-03-09T00:00:00-05:00";
        let (models, days) = report(spring);
        assert!(models.is_empty());
        assert_eq!(
            days,
            [
                ("2026-03-07".into(), 0),
                ("2026-03-08".into(), 0),
                ("2026-03-09".into(), 0)
            ]
        );

        let finish = |at: &str, input| {
            let usage = serde_json::to_string(&TokenUsage {
                input,
                ..Default::default()
            })
            .unwrap();
            db.conn()
                .execute(
                    "INSERT INTO usage_by_run (run,usage,ended) VALUES (?1,?2,?3)",
                    rusqlite::params![at, usage, ms(at)],
                )
                .unwrap();
        };
        finish("2026-03-07T23:59:59.999-06:00", 1);
        finish("2026-03-08T00:00:00-06:00", 2);
        finish("2026-03-08T23:59:59.999-05:00", 4);
        finish(spring, 8);
        finish("2026-03-09T00:00:00.001-05:00", 16);
        let (models, days) = report(spring);
        assert_eq!(models[0].runs, 4);
        assert_eq!(
            days,
            [
                ("2026-03-07".into(), 1),
                ("2026-03-08".into(), 6),
                ("2026-03-09".into(), 8)
            ]
        );

        finish("2026-11-01T00:00:00-05:00", 1);
        finish("2026-11-01T01:30:00-05:00", 2);
        finish("2026-11-01T01:30:00-06:00", 4);
        finish("2026-11-01T23:59:59.999-06:00", 8);
        let (_, days) = report("2026-11-02T01:00:00-06:00");
        assert_eq!(
            days,
            [
                ("2026-10-31".into(), 0),
                ("2026-11-01".into(), 15),
                ("2026-11-02".into(), 0)
            ]
        );
    }
}
