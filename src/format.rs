use chrono::{DateTime, Datelike, Local, Utc};

/// Parse the API's ISO timestamps. Anything unreadable is treated as absent.
pub fn parse_time(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&Utc))
}

/// Whole minutes from `then` to `now`, floored like Math.floor (so a time a few
/// seconds in the future is -1, not 0).
pub fn minutes_between(then: DateTime<Utc>, now: DateTime<Utc>) -> i64 {
    (now - then).num_milliseconds().div_euclid(60_000)
}

/// The row's age column, ported from the web client's compactTime: how long
/// ago the publisher says the article was written.
pub fn compact_time(date: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    let Some(date) = date else { return String::new() };
    let mins = minutes_between(date, now);
    if mins < 1 {
        return "now".into();
    }
    if mins < 60 {
        return format!("{mins}m");
    }
    let hours = mins / 60;
    if hours < 24 {
        return format!("{hours}h");
    }
    let days = hours / 24;
    if days < 7 {
        return format!("{days}d");
    }
    // Older than a week: a date is more useful than a growing day count. Same
    // calendar year drops the year, matching how you'd say it out loud.
    let local = date.with_timezone(&Local);
    if local.year() == now.with_timezone(&Local).year() {
        local.format("%b %-d").to_string()
    } else {
        local.format("%b %-d, %Y").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        parse_time(s).unwrap()
    }

    #[test]
    fn compact_time_steps() {
        let now = t("2026-08-15T12:00:00Z");
        assert_eq!(compact_time(None, now), "");
        assert_eq!(compact_time(Some(t("2026-08-15T11:59:30Z")), now), "now");
        assert_eq!(compact_time(Some(t("2026-08-15T11:20:00Z")), now), "40m");
        assert_eq!(compact_time(Some(t("2026-08-15T09:00:00Z")), now), "3h");
        assert_eq!(compact_time(Some(t("2026-08-12T12:00:00Z")), now), "3d");
        // Mid-day timestamps so the local timezone cannot move the date.
        assert_eq!(compact_time(Some(t("2026-07-01T12:00:00Z")), now), "Jul 1");
        assert_eq!(compact_time(Some(t("2025-07-01T12:00:00Z")), now), "Jul 1, 2025");
    }
}
