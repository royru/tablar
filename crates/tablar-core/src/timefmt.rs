use crate::model::Millis;
use chrono::{Datelike, Local, NaiveDate, TimeZone};

const MINUTE: Millis = 60 * 1000;
const HOUR: Millis = 60 * MINUTE;
const DAY: Millis = 24 * HOUR;

/// Coarse "how long ago" bucket, short enough for a narrow column: `48 h` for the last 48
/// hours, up to `4 weeks`, and then the month as in [`short_date`].
pub fn time_label(ts: Millis, now: Millis) -> String {
    let windows = [
        ("1 h", HOUR),
        ("4 h", 4 * HOUR),
        ("24 h", DAY),
        ("48 h", 2 * DAY),
        ("7 days", 7 * DAY),
        ("14 days", 14 * DAY),
        ("4 weeks", 28 * DAY),
    ];
    let age = now - ts;
    for (label, span) in windows {
        if age < span {
            return label.to_owned();
        }
    }
    match (local_day(ts), local_day(now)) {
        (Some(date), Some(today)) => month_label(date, today),
        _ => String::new(),
    }
}

/// `today`, `19 Mar`, or `Mar ’24` if it was in another year.
pub fn short_date(ts: Millis, now: Millis) -> String {
    match (local_day(ts), local_day(now)) {
        (Some(date), Some(today)) if date == today => "today".to_owned(),
        (Some(date), Some(today)) if date.year() == today.year() => {
            date.format("%-d %b").to_string()
        }
        (Some(date), Some(today)) => month_label(date, today),
        _ => String::new(),
    }
}

fn month_label(date: NaiveDate, today: NaiveDate) -> String {
    let format = if date.year() == today.year() {
        "%b"
    } else {
        "%b ’%y"
    };
    date.format(format).to_string()
}

fn local_day(ts: Millis) -> Option<NaiveDate> {
    let time = Local.timestamp_millis_opt(ts).single()?;
    Some(time.date_naive())
}

/// `now`, `12 min ago`, `3 hours ago`, and then the day as in [`date_label`].
pub fn ago_label(ts: Millis, now: Millis) -> String {
    match now - ts {
        age if age < MINUTE => "now".to_owned(),
        age if age < HOUR => format!("{} min ago", age / MINUTE),
        age if age < 2 * HOUR => "1 hour ago".to_owned(),
        age if age < 12 * HOUR => format!("{} hours ago", age / HOUR),
        _ => date_label(ts, now),
    }
}

/// `today`, `yesterday`, `19 Mar`, or `19 Mar 2024` if it was in another year.
pub fn date_label(ts: Millis, now: Millis) -> String {
    let (Some(date), Some(today)) = (local_day(ts), local_day(now)) else {
        return String::new();
    };
    if date == today {
        "today".to_owned()
    } else if Some(date) == today.pred_opt() {
        "yesterday".to_owned()
    } else if date.year() == today.year() {
        date.format("%-d %b").to_string()
    } else {
        date.format("%-d %b %Y").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_recent_times() {
        let now = 1_700_000_000_000;
        assert_eq!(time_label(now - 1000, now), "1 h");
        assert_eq!(time_label(now - 3 * HOUR, now), "4 h");
        assert_eq!(time_label(now - 20 * DAY, now), "4 weeks");
        // older than 4 weeks: the month
        assert_eq!(time_label(now - 100 * DAY, now), "Aug");
        assert_eq!(time_label(now - 400 * DAY, now), "Oct ’22");
    }

    #[test]
    fn recent_times_are_precise() {
        let now = 1_700_000_000_000;
        assert_eq!(ago_label(now - 59_000, now), "now");
        assert_eq!(ago_label(now + 1000, now), "now");
        assert_eq!(ago_label(now - 12 * MINUTE, now), "12 min ago");
        assert_eq!(ago_label(now - 119 * MINUTE, now), "1 hour ago");
        assert_eq!(ago_label(now - 5 * HOUR, now), "5 hours ago");
        assert_eq!(
            ago_label(now - 9 * DAY, now),
            date_label(now - 9 * DAY, now)
        );
    }

    #[test]
    fn dates_are_as_short_as_possible() {
        let at = |y, m, d, h| {
            Local
                .with_ymd_and_hms(y, m, d, h, 0, 0)
                .unwrap()
                .timestamp_millis()
        };
        let now = at(2026, 12, 26, 9);
        assert_eq!(date_label(at(2026, 12, 26, 1), now), "today");
        // less than 24 hours ago, but on the day before
        assert_eq!(date_label(at(2026, 12, 25, 23), now), "yesterday");
        assert_eq!(date_label(at(2026, 3, 9, 12), now), "9 Mar");
        assert_eq!(date_label(at(2025, 12, 31, 12), now), "31 Dec 2025");

        assert_eq!(short_date(at(2026, 12, 26, 1), now), "today");
        assert_eq!(short_date(at(2026, 12, 25, 23), now), "25 Dec");
        assert_eq!(short_date(at(2025, 12, 31, 12), now), "Dec ’25");
    }
}
