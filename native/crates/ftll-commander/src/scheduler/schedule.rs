//! A schedule's arithmetic, on the commander's clock and the tz database (`jiff`): when it fires
//! next after an instant, and how it reads in words.
//!
//! Fixed times are civil times in their zone, so 09:00 stays 09:00 across a daylight-saving
//! change. A time the change skips (02:30 the night clocks go forward) fires at the same distance
//! past the gap (03:30); a time it repeats (01:30 the night they go back) fires once, the first
//! time. That is jiff's `compatible` choice, the one RFC 5545 and most calendars make.

use ftll_protocol::Millis;
use ftll_protocol::automation::{Preview, Schedule, Weekday, parse_date, parse_time};
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};

/// The zone named `name`, from the tz database.
pub fn zone(name: &str) -> Result<TimeZone, String> {
    TimeZone::get(name.trim())
        .map_err(|_| format!("{name:?} is not a time zone FTLL knows, like Europe/London"))
}

/// This machine's time zone, by its IANA name (`UTC` when it has none).
pub fn local_zone() -> String {
    TimeZone::system().iana_name().unwrap_or("UTC").to_owned()
}

fn instant(at: Millis) -> Timestamp {
    Timestamp::from_millisecond(at).unwrap_or(Timestamp::UNIX_EPOCH)
}

fn time_of(text: &str) -> Result<Time, String> {
    let (h, m, s) = parse_time(text).ok_or_else(|| format!("{text:?} is not a time like 09:00"))?;
    Time::new(h as i8, m as i8, s as i8, 0).map_err(|e| e.to_string())
}

fn date_of(text: &str) -> Result<Date, String> {
    let (y, m, d) = parse_date(text).ok_or_else(|| format!("{text:?} is not a date like 2026-12-24"))?;
    Date::new(y, m, d).map_err(|_| format!("{text} is not a day of the calendar"))
}

/// `date` at `time` in `tz`, as the instant it names (see the module's note on gaps and folds).
fn at(tz: &TimeZone, date: Date, time: Time) -> Result<Zoned, String> {
    tz.to_ambiguous_zoned(DateTime::from_parts(date, time))
        .compatible()
        .map_err(|e| e.to_string())
}

fn ms(zoned: &Zoned) -> Millis {
    zoned.timestamp().as_millisecond()
}

fn ours(day: jiff::civil::Weekday) -> Weekday {
    Weekday::ALL[day.to_monday_zero_offset() as usize]
}

/// Once, at the instant `at`: in UTC, which has no hour a clock change skips or repeats.
pub fn once_at(at: Millis) -> Schedule {
    let utc = instant(at).to_zoned(TimeZone::UTC);
    Schedule::Once {
        date: utc.strftime("%Y-%m-%d").to_string(),
        time: utc.strftime("%H:%M:%S").to_string(),
        timezone: "UTC".into(),
    }
}

/// Whether `schedule` names real things: its zone and, for once, a real day.
pub fn check(schedule: &Schedule) -> Result<(), String> {
    schedule.check()?;
    match schedule {
        Schedule::Once { date, time, timezone } => {
            let tz = zone(timezone)?;
            at(&tz, date_of(date)?, time_of(time)?)?;
        }
        Schedule::FixedTime { time, timezone, .. } => {
            zone(timezone)?;
            time_of(time)?;
        }
        Schedule::Interval { .. } => {}
    }
    Ok(())
}

/// When `schedule` fires first, made at `created`: the first time after `created` (an interval's
/// first beat is one interval in).
pub fn first(schedule: &Schedule, created: Millis) -> Option<Millis> {
    match schedule {
        Schedule::Interval { every_ms } => Some(created + i64::try_from(*every_ms).ok()?),
        _ => next_after(schedule, created, created),
    }
}

/// When `schedule` fires next, strictly after `after`. `anchor` is a time it fired (or was
/// due), which an interval keeps its beat from. `None`: never again.
pub fn next_after(schedule: &Schedule, anchor: Millis, after: Millis) -> Option<Millis> {
    match schedule {
        Schedule::Once { date, time, timezone } => {
            let tz = zone(timezone).ok()?;
            let when = ms(&at(&tz, date_of(date).ok()?, time_of(time).ok()?).ok()?);
            (when > after).then_some(when)
        }
        Schedule::Interval { every_ms } => {
            let every = i64::try_from(*every_ms).ok()?.max(1);
            if anchor > after {
                return Some(anchor);
            }
            // The first beat past `after`: missed beats collapse, and the beat keeps its phase.
            let beats = (after - anchor) / every + 1;
            anchor.checked_add(beats.checked_mul(every)?)
        }
        Schedule::FixedTime {
            time,
            weekdays,
            timezone,
        } => {
            let tz = zone(timezone).ok()?;
            let time = time_of(time).ok()?;
            let mut day = instant(after).to_zoned(tz.clone()).date();
            // At most a week ahead finds every weekday; a day more covers a skipped hour.
            for _ in 0..9 {
                if weekdays.is_empty() || weekdays.contains(&ours(day.weekday())) {
                    let when = ms(&at(&tz, day, time).ok()?);
                    if when > after {
                        return Some(when);
                    }
                }
                day = day.tomorrow().ok()?;
            }
            None
        }
    }
}

/// `at` in the schedule's zone (or this machine's), as a person reads it: "Thu 11 Dec, 09:00 GMT".
pub fn when(schedule: Option<&Schedule>, at: Millis, fallback_zone: &str) -> String {
    let name = match schedule {
        Some(Schedule::Once { timezone, .. } | Schedule::FixedTime { timezone, .. }) => timezone.as_str(),
        _ => fallback_zone,
    };
    let tz = zone(name).unwrap_or(TimeZone::UTC);
    instant(at)
        .to_zoned(tz)
        .strftime("%a %-d %b, %H:%M %Z")
        .to_string()
}

fn hhmm(time: &str) -> String {
    match parse_time(time) {
        Some((h, m, 0)) => format!("{h:02}:{m:02}"),
        Some((h, m, s)) => format!("{h:02}:{m:02}:{s:02}"),
        None => time.to_owned(),
    }
}

fn days(weekdays: &[Weekday]) -> String {
    let mut set: Vec<Weekday> = weekdays.to_vec();
    set.sort();
    set.dedup();
    let weekdays_only = [
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
    ];
    match set.as_slice() {
        [] => "Every day".into(),
        all if all.len() == 7 => "Every day".into(),
        five if five == weekdays_only => "Every weekday".into(),
        [Weekday::Sat, Weekday::Sun] => "Every weekend day".into(),
        [one] => format!("Every {}", long(*one)),
        many => {
            let names: Vec<&str> = many.iter().map(|d| d.short()).collect();
            let (last, rest) = names.split_last().unwrap_or((&"", &[]));
            format!("{} and {last}", rest.join(", "))
        }
    }
}

fn long(day: Weekday) -> &'static str {
    [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ][day.index()]
}

fn every(ms: u64) -> String {
    const MINUTE: u64 = 60_000;
    let (n, unit) = if ms.is_multiple_of(24 * 60 * MINUTE) {
        (ms / (24 * 60 * MINUTE), "day")
    } else if ms.is_multiple_of(60 * MINUTE) {
        (ms / (60 * MINUTE), "hour")
    } else if ms.is_multiple_of(MINUTE) {
        (ms / MINUTE, "minute")
    } else {
        (ms.div_ceil(1000), "second")
    };
    if n == 1 {
        format!("Every {unit}")
    } else {
        format!("Every {n} {unit}s")
    }
}

/// `schedule` in plain words: "Every weekday at 09:00, Europe/London".
pub fn words(schedule: &Schedule) -> String {
    match schedule {
        Schedule::Once { date, time, timezone } => {
            let day = date_of(date)
                .map(|d| d.strftime("%a %-d %b %Y").to_string())
                .unwrap_or_else(|_| date.clone());
            format!("Once, {day} at {}, {timezone}", hhmm(time))
        }
        Schedule::Interval { every_ms } => every(*every_ms),
        Schedule::FixedTime {
            time,
            weekdays,
            timezone,
        } => format!("{} at {}, {timezone}", days(weekdays), hhmm(time)),
    }
}

/// What the editor shows for `schedule` before it is saved, made `now`: its words and its next
/// three fire times.
pub fn preview(schedule: &Schedule, now: Millis, local: &str) -> Result<Preview, String> {
    check(schedule)?;
    let mut next = Vec::new();
    let mut at = first(schedule, now);
    let anchor = at.unwrap_or(now);
    while let Some(time) = at
        && next.len() < 3
    {
        next.push(when(Some(schedule), time, local));
        at = next_after(schedule, anchor, time);
    }
    Ok(Preview {
        words: words(schedule),
        next,
    })
}
