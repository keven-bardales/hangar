//! Wall-clock times on the command line: `hangar snooze <id> 14:30` in, "14:30" or "hace 5
//! min" out. Everything else in Hangar counts milliseconds since the epoch.

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;

/// How far this machine's clock is ahead of UTC right now, in seconds.
#[cfg(unix)]
pub fn local_offset_secs() -> i64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or_default();
    // SAFETY: an all-zero `tm` is a valid value of a plain C struct.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are to live locals; `localtime_r` writes only into `tm`.
    let done = unsafe { libc::localtime_r(&now, &mut tm) };
    if done.is_null() { 0 } else { tm.tm_gmtoff }
}

/// How far this machine's clock is ahead of UTC right now, in seconds.
#[cfg(windows)]
pub fn local_offset_secs() -> i64 {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    // SAFETY: an all-zero struct of integers and arrays is a valid value.
    let mut zone: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the pointer is to a live local the call only writes into.
    let which = unsafe { GetTimeZoneInformation(&mut zone) };
    // 1 is standard time and 2 daylight saving time; anything else has no extra bias.
    let extra = match which {
        1 => zone.StandardBias,
        2 => zone.DaylightBias,
        _ => 0,
    };
    -((zone.Bias + extra) as i64) * 60
}

/// `at_ms` as "14:30" in a zone `offset_secs` ahead of UTC.
pub fn hhmm(at_ms: u64, offset_secs: i64) -> String {
    let local = at_ms as i64 + offset_secs * 1000;
    let minutes = local.rem_euclid(DAY_MS as i64) / MINUTE_MS as i64;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// How long ago `at_ms` was, as a person says it: "recién", "hace 5 min", "hace 2 h".
pub fn ago(at_ms: u64, now_ms: u64) -> String {
    let gone = now_ms.saturating_sub(at_ms);
    match gone {
        g if g < MINUTE_MS => "recién".into(),
        g if g < HOUR_MS => format!("hace {} min", g / MINUTE_MS),
        g if g < DAY_MS => format!("hace {} h", g / HOUR_MS),
        g => format!("hace {} días", g / DAY_MS),
    }
}

/// A span such as `30m`, `2h`, `1h30m`, `45s` or `1d`, in milliseconds.
pub fn parse_span(text: &str) -> Option<u64> {
    let mut total = 0u64;
    let mut digits = String::new();
    for c in text.trim().chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let unit = match c {
            's' => 1_000,
            'm' => MINUTE_MS,
            'h' => HOUR_MS,
            'd' => DAY_MS,
            _ => return None,
        };
        total = total.checked_add(digits.parse::<u64>().ok()?.checked_mul(unit)?)?;
        digits.clear();
    }
    (digits.is_empty() && total > 0).then_some(total)
}

/// When it next is `hh:mm` in a zone `offset_secs` ahead of UTC: today, or tomorrow when that
/// time already passed.
pub fn next_at(text: &str, now_ms: u64, offset_secs: i64) -> Option<u64> {
    let (hour, minute) = text.trim().split_once(':')?;
    let (hour, minute): (u64, u64) = (hour.parse().ok()?, minute.parse().ok()?);
    if hour > 23 || minute > 59 {
        return None;
    }
    let offset_ms = offset_secs * 1000;
    let local_now = now_ms as i64 + offset_ms;
    let midnight = local_now - local_now.rem_euclid(DAY_MS as i64);
    let mut at = midnight + (hour * HOUR_MS + minute * MINUTE_MS) as i64;
    if at <= local_now {
        at += DAY_MS as i64;
    }
    u64::try_from(at - offset_ms).ok()
}

/// `30m`, `2h` or `hh:mm`, as the moment it names after `now_ms`.
pub fn parse_until(text: &str, now_ms: u64) -> Option<u64> {
    match text.contains(':') {
        true => next_at(text, now_ms, local_offset_secs()),
        false => parse_span(text).map(|span| now_ms + span),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-11-28 13:00 UTC.
    const NOW: u64 = 1_795_870_800_000;

    #[test]
    fn spans_add_their_units_and_refuse_anything_else() {
        assert_eq!(parse_span("30m"), Some(30 * MINUTE_MS));
        assert_eq!(parse_span("1h30m"), Some(90 * MINUTE_MS));
        assert_eq!(parse_span("2d"), Some(2 * DAY_MS));
        assert_eq!(parse_span("45s"), Some(45_000));
        for bad in ["", "30", "m", "3x", "0m", "-5m"] {
            assert_eq!(parse_span(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_clock_time_is_today_or_tomorrow_in_the_local_zone() {
        // Six hours behind UTC, it is 07:00 there.
        let behind = -6 * 3600;
        assert_eq!(hhmm(NOW, behind), "07:00");
        assert_eq!(next_at("07:30", NOW, behind), Some(NOW + 30 * MINUTE_MS));
        assert_eq!(next_at("06:00", NOW, behind), Some(NOW + 23 * HOUR_MS), "tomorrow");
        assert_eq!(next_at("13:00", NOW, 0), Some(NOW + DAY_MS), "now is already past");
        assert_eq!(hhmm(NOW, 3600), "14:00");
        assert_eq!(next_at("24:00", NOW, 0), None);
        assert_eq!(next_at("7", NOW, 0), None);
    }

    #[test]
    fn ago_reads_like_a_person_says_it() {
        assert_eq!(ago(NOW - 5_000, NOW), "recién");
        assert_eq!(ago(NOW - 5 * MINUTE_MS, NOW), "hace 5 min");
        assert_eq!(ago(NOW - 3 * HOUR_MS, NOW), "hace 3 h");
        assert_eq!(ago(NOW - 2 * DAY_MS, NOW), "hace 2 días");
    }
}
