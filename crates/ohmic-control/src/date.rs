//! The date as ngspice writes it.

use std::time::{SystemTime, UNIX_EPOCH};

const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The present date and time in UTC. The time zone of the user is not known
/// without a further dependency.
pub(crate) fn now() -> String {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    format!("{} UTC", format(elapsed.as_secs()))
}

/// Seconds since 1970 as `Fri Dec 25 17:48:07  2026`.
fn format(seconds: u64) -> String {
    let days = seconds / 86400;
    let time = seconds % 86400;
    let leap = |year: u64| {
        (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
    };
    let (mut year, mut rest) = (1970, days);
    loop {
        let length = if leap(year) { 366 } else { 365 };
        if rest < length {
            break;
        }
        rest -= length;
        year += 1;
    }
    let mut month = 0;
    for (at, length) in [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31].into_iter().enumerate() {
        let length = if at == 1 && leap(year) { 29 } else { length };
        month = at;
        if rest < length {
            break;
        }
        rest -= length;
    }
    let (day, name) = (rest + 1, DAYS[(days % 7) as usize]);
    let (hours, minutes, seconds) = (time / 3600, time / 60 % 60, time % 60);
    let month = MONTHS[month];
    format!("{name} {month} {day:2} {hours:02}:{minutes:02}:{seconds:02}  {year}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_count_leap_years() {
        assert_eq!(format(0), "Thu Jan  1 00:00:00  1970");
        assert_eq!(format(951_825_600), "Tue Feb 29 12:00:00  2000");
        assert_eq!(format(1_798_220_887), "Fri Dec 25 17:48:07  2026");
        assert_eq!(format(1_798_761_599), "Thu Dec 31 23:59:59  2026");
    }
}
