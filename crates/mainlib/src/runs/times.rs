//! Reads the times that systemd and Docker write.

/// Milliseconds since 1970 of a date in UTC.
fn epoch(date: &str, clock: &str) -> Option<u64> {
    let mut date = date.splitn(3, '-').map(str::parse::<i64>);
    let mut next = || date.next()?.ok();
    let (year, month, day) = (next()?, next()?, next()?);
    let mut clock = clock.splitn(3, ':');
    let hour: u64 = clock.next()?.parse().ok()?;
    let minute: u64 = clock.next()?.parse().ok()?;
    let second: f64 = clock.next()?.parse().ok()?;
    if !(1970..10_000).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Counts the days with years that begin in March, so a leap day comes last.
    let years = if month <= 2 { year - 1 } else { year };
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = 365 * years + years / 4 - years / 100 + years / 400 + day_of_year - 719_468;
    let seconds = u64::try_from(days).ok()? * 86_400 + hour * 3600 + minute * 60;
    Some(seconds * 1000 + (second * 1000.0) as u64)
}

/// `Thu 2026-12-24 05:12:17 UTC`, as systemd writes it. Nothing for "never".
pub fn moment(text: &str) -> Option<u64> {
    let mut words = text.split(' ').skip(1);
    epoch(words.next()?, words.next()?)
}

/// `2026-12-24T05:12:17.123456789Z`, as Docker writes it. Year 1 means "never".
pub fn stamp(text: &str) -> Option<u64> {
    let (date, clock) = text.strip_suffix('Z')?.split_once('T')?;
    epoch(date, clock)
}

/// `1h 2min 3.5s` in milliseconds. Nothing for "infinity".
pub fn span(text: &str) -> Option<u64> {
    let mut total = 0.0;
    for word in text.split_whitespace() {
        let unit_at = word.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let (number, unit) = word.split_at(unit_at);
        let factor = match unit {
            "us" => 0.001,
            "ms" => 1.0,
            "s" => 1000.0,
            "min" => 60_000.0,
            "h" => 3_600_000.0,
            "d" => 86_400_000.0,
            "w" => 604_800_000.0,
            "month" => 2_629_800_000.0,
            "y" => 31_557_600_000.0,
            _ => return None,
        };
        total += number.parse::<f64>().ok()? * factor;
    }
    (!text.trim().is_empty()).then_some(total as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_become_milliseconds() {
        assert_eq!(moment("Thu 1970-01-01 00:00:00 UTC"), Some(0));
        assert_eq!(
            moment("Thu 2026-12-24 05:12:17 UTC"),
            Some(1_798_089_137_000)
        );
        assert_eq!(
            moment("Thu 2024-02-29 23:59:59 UTC"),
            Some(1_709_251_199_000)
        );
        assert_eq!(
            moment("Fri 2024-03-01 00:00:00 UTC"),
            Some(1_709_251_200_000)
        );
        assert_eq!(
            moment("Wed 2025-01-01 00:00:00 UTC"),
            Some(1_735_689_600_000)
        );
        for never in [
            "",
            "n/a",
            "Thu 2026-12-24",
            "Thu 2026-13-01 00:00:00 UTC",
            "Mon 1969-12-31 00:00:00 UTC",
        ] {
            assert_eq!(moment(never), None, "{never}");
        }
        assert_eq!(stamp("2026-12-24T05:12:17.5Z"), Some(1_798_089_137_500));
        assert_eq!(stamp("0001-01-01T00:00:00Z"), None);
    }

    #[test]
    fn spans_become_milliseconds() {
        assert_eq!(span("18min 11.470152s"), Some(1_091_470));
        assert_eq!(span("1y 1month 1w 1d 1h 1ms 5us"), Some(34_882_200_001));
        for never in ["", "infinity", "5 parsecs", "5"] {
            assert_eq!(span(never), None, "{never}");
        }
    }
}
