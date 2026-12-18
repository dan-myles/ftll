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
