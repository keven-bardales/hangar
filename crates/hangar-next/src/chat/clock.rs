//! A turn's time in the window's own time zone. The transcript writes UTC
//! (`2026-11-27T14:05:09.123Z`); the system converts it with its own rules, daylight saving
//! included, through `localtime_r` on Unix and `SystemTimeToTzSpecificLocalTime` on Windows.

const MONTHS: [&str; 12] =
    ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];

/// A date and time of day, to the minute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

/// How a turn's time reads: `14:05` today, `27 nov 14:05` another day of this year, `27 nov
/// 2025 14:05` before it. `None` when the transcript's time cannot be read; UTC with its label
/// when the system cannot convert it.
pub fn turn_time(at: &str) -> Option<String> {
    let seconds = parse(at)?;
    match (local(seconds), local(hangar_core::ids::now_ms() as i64 / 1000)) {
        (Some(then), Some(today)) => Some(label(then, today)),
        _ => {
            let utc = civil(seconds);
            Some(format!("{:02}:{:02} UTC", utc.hour, utc.minute))
        }
    }
}

pub fn label(then: Civil, today: Civil) -> String {
    let clock = format!("{:02}:{:02}", then.hour, then.minute);
    let month = MONTHS[(then.month.clamp(1, 12) - 1) as usize];
    if (then.year, then.month, then.day) == (today.year, today.month, today.day) {
        clock
    } else if then.year == today.year {
        format!("{} {month} {clock}", then.day)
    } else {
        format!("{} {month} {} {clock}", then.day, then.year)
    }
}

/// How long something took, as the work fold says it: `12s`, `1m 36s`, `2h 5m`.
pub fn duration(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds {
        0..=59 => format!("{}s", seconds.max(1)),
        60..=3599 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
    }
}

/// Seconds since the epoch of an ISO 8601 time: `Z`, an offset such as `-03:00`, or none,
/// which counts as UTC.
pub fn parse(at: &str) -> Option<i64> {
    let (date, time) = at.trim().split_once('T')?;
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    let hour: i64 = time.get(0..2)?.parse().ok()?;
    let minute: i64 = time.get(3..5)?.parse().ok()?;
    let second: i64 = time.get(6..8).and_then(|s| s.parse().ok()).unwrap_or(0);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    // The zone starts after the minutes, where no `-` of the date can be confused with it.
    let zone = time.get(5..).and_then(|t| t.find(['Z', '+', '-'])).map(|at| at + 5);
    let offset = match zone.map(|at| &time[at..]) {
        None | Some("Z") => 0,
        Some(sign_and_rest) => {
            let sign = if sign_and_rest.starts_with('-') { -1 } else { 1 };
            let rest = &sign_and_rest[1..];
            let hours: i64 = rest.get(0..2)?.parse().ok()?;
            let minutes: i64 = rest.get(3..5).or(rest.get(2..4)).unwrap_or("0").parse().ok()?;
            sign * (hours * 3600 + minutes * 60)
        }
    };
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

/// The UTC date and time of a count of seconds since the epoch.
pub fn civil(seconds: i64) -> Civil {
    let days = seconds.div_euclid(86_400);
    let in_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    Civil { year, month, day, hour: (in_day / 3600) as u32, minute: (in_day % 3600 / 60) as u32 }
}

// Howard Hinnant's day counting, valid for every date a transcript holds.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The local date and time of a count of seconds since the epoch, by the system's rules.
#[cfg(unix)]
pub fn local(seconds: i64) -> Option<Civil> {
    let time = seconds as libc::time_t;
    // SAFETY: a zeroed `tm` is a valid value of a plain C struct of integers and a pointer.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are to live locals; `localtime_r` writes only into `tm` and is
    // the thread-safe form, so no other thread's call can change the result.
    let done = unsafe { libc::localtime_r(&time, &mut tm) };
    if done.is_null() {
        return None;
    }
    Some(Civil {
        year: i64::from(tm.tm_year) + 1900,
        month: (tm.tm_mon + 1) as u32,
        day: tm.tm_mday as u32,
        hour: tm.tm_hour as u32,
        minute: tm.tm_min as u32,
    })
}

#[cfg(windows)]
pub fn local(seconds: i64) -> Option<Civil> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
    let utc = civil(seconds);
    let year = u16::try_from(utc.year).ok()?;
    let at = SYSTEMTIME {
        wYear: year,
        wMonth: utc.month as u16,
        wDayOfWeek: 0,
        wDay: utc.day as u16,
        wHour: utc.hour as u16,
        wMinute: utc.minute as u16,
        wSecond: 0,
        wMilliseconds: 0,
    };
    let mut there = SYSTEMTIME { ..at };
    // SAFETY: both pointers are to live locals, and a null zone asks for the system's current
    // one, rules for that date included.
    let done = unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &at, &mut there) };
    (done != 0).then(|| Civil {
        year: i64::from(there.wYear),
        month: u32::from(there.wMonth),
        day: u32::from(there.wDay),
        hour: u32::from(there.wHour),
        minute: u32::from(there.wMinute),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i64, month: u32, day: u32, hour: u32, minute: u32) -> Civil {
        Civil { year, month, day, hour, minute }
    }

    #[test]
    fn a_transcript_time_is_read_with_its_zone() {
        let z = parse("2026-11-27T14:05:09.123Z").unwrap();
        assert_eq!(civil(z), at(2026, 11, 27, 14, 5));
        assert_eq!(parse("2026-11-27T11:05:09-03:00"), Some(z), "an offset is taken away");
        assert_eq!(parse("2026-11-27T16:05:09+02:00"), Some(z));
        assert_eq!(parse("2026-11-27T14:05:09"), Some(z), "no zone counts as UTC");
        assert_eq!(parse("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(civil(parse("2024-02-29T23:59:00Z").unwrap()), at(2024, 2, 29, 23, 59));
        assert_eq!(parse("sin hora"), None);
        assert_eq!(parse("2026-13-01T00:00:00Z"), None);
    }

    #[test]
    fn today_shows_the_clock_and_other_days_their_date() {
        let today = at(2026, 11, 28, 9, 0);
        assert_eq!(label(at(2026, 11, 28, 8, 4), today), "08:04");
        assert_eq!(label(at(2026, 11, 27, 23, 50), today), "27 nov 23:50");
        assert_eq!(label(at(2025, 1, 3, 7, 0), today), "3 ene 2025 07:00");
    }

    #[test]
    fn a_duration_reads_in_seconds_minutes_or_hours() {
        assert_eq!(duration(400), "1s");
        assert_eq!(duration(12_400), "12s");
        assert_eq!(duration(96_000), "1m 36s");
        assert_eq!(duration(245_000), "4m 5s");
        assert_eq!(duration(7_500_000), "2h 5m");
    }

    #[test]
    fn the_system_converts_a_time_and_keeps_its_minutes() {
        let then = parse("2026-07-01T12:34:00Z").unwrap();
        let local = local(then).expect("the system converts a time of this year");
        // Every zone is a whole number of quarter hours from UTC.
        assert_eq!(local.minute % 15, 34 % 15);
        assert!(turn_time("2026-07-01T12:34:00Z").is_some());
        assert_eq!(turn_time("sin hora"), None);
    }
}
