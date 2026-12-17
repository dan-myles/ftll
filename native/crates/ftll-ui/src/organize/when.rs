//! A snooze's wake time, typed: a duration (`2h`, `90 minutes`, `1h 30m`), a time (`9am`,
//! `17:30`, `noon`), a day (`tomorrow`, `friday`, `dec 24`, `2026-12-24`), or a day and a time
//! (`tomorrow 9am`, `fri at 17:00`). Days and times are the device's own wall clock, so a day
//! without a time wakes at 09:00, and a time already past today means tomorrow.

use crate::theme::Language;
use jiff::civil::{Date, Time, Weekday};
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};

/// The latest a snooze may wake: a year out. Anything later is a typo or "until I wake it".
const LONGEST_MS: i64 = 366 * 24 * 3_600_000;
/// When a day without a time wakes.
const MORNING: (i8, i8) = (9, 0);

/// When `text` wakes a thread, in wall-clock milliseconds, read at `now` in `zone`; or why it
/// can't, in words for the dialog.
pub fn parse(text: &str, now: i64, zone: &TimeZone) -> Result<i64, &'static str> {
    let text = text.trim().to_lowercase();
    let text = text
        .split_whitespace()
        .map(|word| match word {
            "hoy" => "today",
            "mañana" => "tomorrow",
            "lunes" => "monday",
            "martes" => "tuesday",
            "miércoles" | "miercoles" => "wednesday",
            "jueves" => "thursday",
            "viernes" => "friday",
            "sábado" | "sabado" => "saturday",
            "domingo" => "sunday",
            "mediodía" | "mediodia" => "noon",
            "medianoche" => "midnight",
            "próxima" | "proxima" | "próximo" | "proximo" => "next",
            "ene" | "enero" => "jan",
            "febrero" => "feb",
            "marzo" => "mar",
            "abr" | "abril" => "apr",
            "mayo" => "may",
            "junio" => "jun",
            "julio" => "jul",
            "ago" | "agosto" => "aug",
            "septiembre" | "setiembre" => "sep",
            "octubre" => "oct",
            "noviembre" => "nov",
            "dic" | "diciembre" => "dec",
            "en" => "in",
            "día" | "días" | "dia" | "dias" => "days",
            "hora" | "horas" => "hours",
            "minuto" | "minutos" => "minutes",
            "semana" => "week",
            "semanas" => "weeks",
            "y" => "and",
            "a" | "las" | "la" | "de" => "at",
            _ => word,
        })
        .collect::<Vec<_>>()
        .join(" ");
    if text.is_empty() {
        return Err("Type when it should wake.");
    }
    let at = match duration(&text) {
        Some(ms) => now.saturating_add(ms),
        None => civil(&text, now, zone)?,
    };
    if at <= now {
        return Err("That time has passed.");
    }
    if at - now > LONGEST_MS {
        return Err("Pick a time within a year.");
    }
    Ok(at)
}

/// How `at` reads in the dialog and the toast: `Fri 12 Dec, 09:00`, with the year when it's not
/// this one.
pub fn describe(language: Language, at: i64, now: i64, zone: &TimeZone) -> String {
    let (Some(at), Some(now)) = (zoned(at, zone), zoned(now, zone)) else {
        return String::new();
    };
    if language == Language::Spanish {
        let day =
            ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"][at.weekday().to_monday_zero_offset() as usize];
        let month = [
            "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
        ][at.month() as usize - 1];
        let year = if at.year() == now.year() {
            String::new()
        } else {
            format!(" {}", at.year())
        };
        return format!("{day} {} {month}{year}, {}", at.day(), at.strftime("%H:%M"));
    }
    let format = if at.year() == now.year() {
        "%a %-d %b, %H:%M"
    } else {
        "%a %-d %b %Y, %H:%M"
    };
    at.strftime(format).to_string()
}

pub(super) fn preview(language: Language, at: i64, now: i64, zone: &TimeZone) -> String {
    let (Some(at), Some(now)) = (zoned(at, zone), zoned(now, zone)) else {
        return String::new();
    };
    let year = if at.year() == now.year() {
        String::new()
    } else {
        format!(", {}", at.year())
    };
    if language == Language::Spanish {
        let day = [
            "Lunes",
            "Martes",
            "Miércoles",
            "Jueves",
            "Viernes",
            "Sábado",
            "Domingo",
        ][at.weekday().to_monday_zero_offset() as usize];
        let month = [
            "enero",
            "febrero",
            "marzo",
            "abril",
            "mayo",
            "junio",
            "julio",
            "agosto",
            "septiembre",
            "octubre",
            "noviembre",
            "diciembre",
        ][at.month() as usize - 1];
        return format!(
            "{day}, {} de {month}{year} a las {}",
            at.day(),
            at.strftime("%H:%M")
        );
    }
    let clock = if at.minute() == 0 { "%-I %p" } else { "%-I:%M %p" };
    format!("{}{year} at {}", at.strftime("%A, %B %-d"), at.strftime(clock))
}

fn zoned(ms: i64, zone: &TimeZone) -> Option<Zoned> {
    Some(Timestamp::from_millisecond(ms).ok()?.to_zoned(zone.clone()))
}

/// `2h`, `in 90 minutes`, `1h 30m`, `3 days`: the whole text as a sum of amounts with units.
fn duration(text: &str) -> Option<i64> {
    let text = text.strip_prefix("in ").unwrap_or(text);
    let mut rest = text.trim();
    let mut total: i64 = 0;
    let mut parts = 0;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        if digits == 0 {
            return None;
        }
        let amount: i64 = rest[..digits].parse().ok()?;
        rest = rest[digits..].trim_start();
        let unit_end = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let unit = match &rest[..unit_end] {
            "m" | "min" | "mins" | "minute" | "minutes" => 60_000,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000,
            "d" | "day" | "days" => 24 * 3_600_000,
            "w" | "wk" | "wks" | "week" | "weeks" => 7 * 24 * 3_600_000,
            _ => return None,
        };
        total = total.checked_add(amount.checked_mul(unit)?)?;
        rest = rest[unit_end..].trim_start_matches([' ', ',']);
        rest = rest.strip_prefix("and ").unwrap_or(rest);
        parts += 1;
    }
    (parts > 0).then_some(total)
}

pub(super) const UNREAD: &str = "Try 2h, 9am, tomorrow 9am, friday 17:00 or 2026-12-24.";

/// A day, a time, or both, in `zone`.
fn civil(text: &str, now: i64, zone: &TimeZone) -> Result<i64, &'static str> {
    let today = zoned(now, zone).ok_or(UNREAD)?;
    let words: Vec<&str> = text
        .split_whitespace()
        .filter(|w| *w != "at" && *w != "on")
        .collect();
    // The longest run of leading words that names a day; whatever follows is the time.
    let mut day = None;
    let mut used = 0;
    for take in (1..=words.len().min(3)).rev() {
        if let Some(date) = day_of(&words[..take], today.date()) {
            day = Some(date);
            used = take;
            break;
        }
    }
    let time = match &words[used..] {
        [] => None,
        rest => Some(time_of(&rest.join(" ")).ok_or(UNREAD)?),
    };
    let (date, time) = match (day, time) {
        (None, None) => return Err(UNREAD),
        (Some(date), time) => (date, time.unwrap_or(Time::constant(MORNING.0, MORNING.1, 0, 0))),
        // A time alone: today's, or tomorrow's once today's has passed.
        (None, Some(time)) => {
            let date = today.date();
            let at = to_ms(date, time, zone).ok_or(UNREAD)?;
            if at > now {
                return Ok(at);
            }
            (date.tomorrow().map_err(|_| UNREAD)?, time)
        }
    };
    to_ms(date, time, zone).ok_or(UNREAD)
}

fn to_ms(date: Date, time: Time, zone: &TimeZone) -> Option<i64> {
    Some(
        date.to_datetime(time)
            .to_zoned(zone.clone())
            .ok()?
            .timestamp()
            .as_millisecond(),
    )
}

/// `today`, `tomorrow`, a weekday (its next one, a week out when it's today), `next week`
/// (Monday), `dec 24` or `24 dec` (this year's, or next year's once passed), `2026-12-24`.
fn day_of(words: &[&str], today: Date) -> Option<Date> {
    match words {
        ["today" | "tonight"] => Some(today),
        ["tomorrow" | "tmrw" | "tmr"] => today.tomorrow().ok(),
        ["next", "week"] => next(today, Weekday::Monday),
        [word] if word.len() == 10 => word.parse::<Date>().ok(),
        [word] => weekday(word).and_then(|day| next(today, day)),
        ["next", word] => weekday(word).and_then(|day| next(today, day)),
        [a, b] => {
            let (month, day) = match (month(a), month(b)) {
                (Some(m), None) => (m, b.parse::<i8>().ok()?),
                (None, Some(m)) => (m, a.parse::<i8>().ok()?),
                _ => return None,
            };
            let this = Date::new(today.year(), month, day).ok()?;
            if this >= today {
                Some(this)
            } else {
                Date::new(today.year() + 1, month, day).ok()
            }
        }
        _ => None,
    }
}

/// The next `day` after `today`.
fn next(today: Date, day: Weekday) -> Option<Date> {
    let ahead = (day.to_monday_zero_offset() - today.weekday().to_monday_zero_offset()).rem_euclid(7);
    let ahead = if ahead == 0 { 7 } else { ahead };
    today.checked_add(jiff::Span::new().days(i64::from(ahead))).ok()
}

fn weekday(word: &str) -> Option<Weekday> {
    const DAYS: [(&str, Weekday); 7] = [
        ("monday", Weekday::Monday),
        ("tuesday", Weekday::Tuesday),
        ("wednesday", Weekday::Wednesday),
        ("thursday", Weekday::Thursday),
        ("friday", Weekday::Friday),
        ("saturday", Weekday::Saturday),
        ("sunday", Weekday::Sunday),
    ];
    let word = word.trim_end_matches('.');
    (word.len() >= 3)
        .then(|| {
            DAYS.iter()
                .find(|(name, _)| name.starts_with(word))
                .map(|(_, day)| *day)
        })
        .flatten()
}

fn month(word: &str) -> Option<i8> {
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let word = word.trim_end_matches('.');
    if word.len() < 3 {
        return None;
    }
    let at = MONTHS.iter().position(|name| name.starts_with(word))?;
    i8::try_from(at + 1).ok()
}

/// `9`, `9am`, `9 pm`, `9:30`, `21:00`, `9.30pm`, `noon`, `midnight`.
fn time_of(text: &str) -> Option<Time> {
    match text {
        "noon" | "midday" => return Some(Time::constant(12, 0, 0, 0)),
        "midnight" => return Some(Time::constant(0, 0, 0, 0)),
        "morning" => return Some(Time::constant(MORNING.0, MORNING.1, 0, 0)),
        "evening" | "tonight" => return Some(Time::constant(19, 0, 0, 0)),
        _ => {}
    }
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let (clock, half) = if let Some(clock) = compact.strip_suffix("am") {
        (clock, Some(false))
    } else if let Some(clock) = compact.strip_suffix("pm") {
        (clock, Some(true))
    } else {
        (compact.as_str(), None)
    };
    let (hour, minute) = match clock.split_once([':', '.']) {
        Some((h, m)) if m.len() == 2 => (h.parse::<i8>().ok()?, m.parse::<i8>().ok()?),
        Some(_) => return None,
        None if clock.len() <= 2 => (clock.parse::<i8>().ok()?, 0),
        None => return None,
    };
    let hour = match half {
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some(false) => hour % 12,
        Some(true) => hour % 12 + 12,
        None => hour,
    };
    Time::new(hour, minute, 0, 0).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Friday 11 December 2026, 14:00 in London.
    fn at() -> (i64, TimeZone) {
        let zone = TimeZone::get("Europe/London").unwrap();
        let now = Date::constant(2026, 12, 11)
            .to_datetime(Time::constant(14, 0, 0, 0))
            .to_zoned(zone.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();
        (now, zone)
    }

    fn reads(text: &str) -> String {
        let (now, zone) = at();
        match parse(text, now, &zone) {
            Ok(ms) => describe(Language::English, ms, now, &zone),
            Err(error) => format!("error: {error}"),
        }
    }

    #[test]
    fn durations_days_and_times_read_on_the_devices_clock() {
        for (text, wakes) in [
            ("2h", "Fri 11 Dec, 16:00"),
            ("in 90 minutes", "Fri 11 Dec, 15:30"),
            ("1h 30m", "Fri 11 Dec, 15:30"),
            ("3 days", "Mon 14 Dec, 14:00"),
            ("5pm", "Fri 11 Dec, 17:00"),
            ("9am", "Sat 12 Dec, 09:00"),
            ("17:45", "Fri 11 Dec, 17:45"),
            ("noon", "Sat 12 Dec, 12:00"),
            ("tomorrow", "Sat 12 Dec, 09:00"),
            ("mañana a las 9am", "Sat 12 Dec, 09:00"),
            ("viernes 17:00", "Fri 18 Dec, 17:00"),
            ("en 2 días", "Sun 13 Dec, 14:00"),
            ("Tomorrow at 8:15 PM", "Sat 12 Dec, 20:15"),
            ("friday", "Fri 18 Dec, 09:00"),
            ("mon 17:00", "Mon 14 Dec, 17:00"),
            ("next week", "Mon 14 Dec, 09:00"),
            ("dec 24", "Thu 24 Dec, 09:00"),
            ("3 de enero a las 10", "Sun 3 Jan 2027, 10:00"),
            ("3 jan 10am", "Sun 3 Jan 2027, 10:00"),
            ("2027-02-01 18:30", "Mon 1 Feb 2027, 18:30"),
        ] {
            assert_eq!(reads(text), wakes, "{text}");
        }
    }

    #[test]
    fn the_past_nonsense_and_far_futures_say_why() {
        for (text, why) in [
            ("", "Type when it should wake."),
            ("2026-12-01", "That time has passed."),
            ("2028-01-01", "Pick a time within a year."),
            (
                "whenever",
                "Try 2h, 9am, tomorrow 9am, friday 17:00 or 2026-12-24.",
            ),
            ("25:00", "Try 2h, 9am, tomorrow 9am, friday 17:00 or 2026-12-24."),
            ("13pm", "Try 2h, 9am, tomorrow 9am, friday 17:00 or 2026-12-24."),
        ] {
            assert_eq!(reads(text), format!("error: {why}"), "{text}");
        }
    }
}
