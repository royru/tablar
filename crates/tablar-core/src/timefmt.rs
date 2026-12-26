use crate::model::Millis;
use chrono::{Local, TimeZone};

const HOUR: Millis = 60 * 60 * 1000;
const DAY: Millis = 24 * HOUR;

/// Coarse "how long ago" bucket, ported from the legacy `getTimeLabel`.
pub fn time_label(ts: Millis, now: Millis) -> String {
    let windows = [
        ("last hour", HOUR),
        ("last 4 hours", 4 * HOUR),
        ("last 24 hours", DAY),
        ("last 48 hours", 2 * DAY),
        ("last 7 days", 7 * DAY),
        ("last 14 days", 14 * DAY),
        ("last 4 weeks", 28 * DAY),
    ];
    let age = now - ts;
    for (label, span) in windows {
        if age < span {
            return label.to_owned();
        }
    }
    match Local.timestamp_millis_opt(ts).single() {
        Some(dt) => dt.format("%b %Y").to_string(),
        None => String::new(),
    }
}

/// e.g. `Tue Mar 19 2024`, like JS `Date.toDateString()`.
pub fn date_string(ts: Millis) -> String {
    match Local.timestamp_millis_opt(ts).single() {
        Some(dt) => dt.format("%a %b %d %Y").to_string(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_recent_times() {
        let now = 1_700_000_000_000;
        assert_eq!(time_label(now - 1000, now), "last hour");
        assert_eq!(time_label(now - 3 * HOUR, now), "last 4 hours");
        assert_eq!(time_label(now - 20 * DAY, now), "last 4 weeks");
        // older than 4 weeks: month and year
        let label = time_label(now - 100 * DAY, now);
        assert!(label.ends_with("2023"), "{label}");
    }
}
