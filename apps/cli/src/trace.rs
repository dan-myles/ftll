//! A local trace summary, also available for the last day through `ftll doctor`.

use ftll_satellite::{config, trace};
use std::{path::Path, process::ExitCode};

const USAGE: &str = "usage: ftll trace [summary] [--since 30m|2h|7d] [--limit N] [--data-dir PATH] [--json]";

fn since(duration: &str) -> Option<i64> {
    let (n, unit) = duration.split_at_checked(duration.len().checked_sub(1)?)?;
    let multiplier = match unit {
        "s" => 1000,
        "m" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        _ => return None,
    };
    let n = n.parse::<i64>().ok().filter(|n| *n > 0)?;
    jiff::Timestamp::now()
        .as_millisecond()
        .checked_sub(n.checked_mul(multiplier)?)
}

pub fn finding(dir: &Path) -> Option<String> {
    let result = trace::summary(dir, since("1d")).ok()??;
    let run = result.spans.iter().find(|s| s.name == "run")?;
    let cap = if result.truncated { " (recent sample)" } else { "" };
    Some(format!(
        "In the past day, {} runs finished{cap}. Median time {:.1} s, 90th percentile {:.1} s. {} failed, {} interrupted.",
        run.count,
        run.p50_ms as f64 / 1000.0,
        run.p90_ms as f64 / 1000.0,
        run.failed,
        run.interrupted
    ))
}

pub fn run(args: Vec<String>) -> ExitCode {
    let mut args = args.into_iter().peekable();
    if args.peek().is_some_and(|s| s == "summary") {
        args.next();
    }
    let (mut window, mut root, mut limit, mut json) = (None, None, 20, false);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--since" => window = args.next().and_then(|s| since(&s)),
            "--data-dir" => root = args.next().map(std::path::PathBuf::from),
            "--limit" => limit = args.next().and_then(|n| n.parse().ok()).unwrap_or(0),
            "--json" => {
                json = true;
                continue;
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
        if (flag == "--since" && window.is_none()) || (flag == "--data-dir" && root.is_none()) || limit == 0 {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    }
    let result = root
        .map(Ok)
        .unwrap_or_else(config::default_data_dir)
        .map_err(|e| e.to_string())
        .and_then(|dir| trace::summary(&dir, window));
    let mut report = match result {
        Ok(Some(report)) => report,
        Ok(None) => {
            eprintln!("ftll trace: no satellite database here. Use --data-dir to select one.");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("ftll trace: {e}");
            return ExitCode::FAILURE;
        }
    };
    report.truncated |= report.spans.len() > limit;
    report.spans.truncate(limit);
    if json {
        println!("{}", serde_json::to_string(&report).expect("timing summary"));
    } else {
        if report.truncated {
            println!("Showing a sample. FTLL reads at most the newest 100,000 runs and 100,000 items.");
        }
        if report.spans.is_empty() {
            println!("No timed operations finished in this window.");
            return ExitCode::SUCCESS;
        }
        println!(
            "{:<12} {:>8} {:>10} {:>10} {:>10} {:>12} {:>8}",
            "Operation", "Count", "p50 ms", "p90 ms", "Max ms", "Interrupted", "Failed"
        );
        for s in report.spans {
            println!(
                "{:<12} {:>8} {:>10} {:>10} {:>10} {:>12} {:>8}",
                s.name, s.count, s.p50_ms, s.p90_ms, s.max_ms, s.interrupted, s.failed
            );
        }
    }
    ExitCode::SUCCESS
}
