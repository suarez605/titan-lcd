use chrono::{Datelike, Local, Timelike};

use crate::model::ClockState;

const WEEKDAYS_EN: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

const MONTHS_EN: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Time format of the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockFormat {
    H24,
    H12,
}

impl ClockFormat {
    pub fn parse(text: &str) -> Self {
        if text == "12h" {
            Self::H12
        } else {
            Self::H24
        }
    }
}

/// Returns the localized time and date for the UI.
pub fn now(format: ClockFormat) -> ClockState {
    format_at(Local::now(), format)
}

fn format_at(dt: chrono::DateTime<Local>, format: ClockFormat) -> ClockState {
    let hour = dt.hour();
    let (hour12, suffix) = {
        let h12 = match hour % 12 {
            0 => 12,
            h => h,
        };
        let suffix = if hour < 12 { "AM" } else { "PM" };
        (h12, suffix)
    };

    let time = match format {
        ClockFormat::H24 => format!("{:02}:{:02}:{:02}", hour, dt.minute(), dt.second()),
        ClockFormat::H12 => format!(
            "{:02}:{:02}:{:02} {}",
            hour12,
            dt.minute(),
            dt.second(),
            suffix
        ),
    };

    let weekday = WEEKDAYS_EN[dt.weekday().num_days_from_monday() as usize];
    let month = MONTHS_EN[(dt.month0()) as usize];
    let date = format!("{weekday}, {month} {}, {}", dt.day(), dt.year());

    ClockState { time, date }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn formats_24h_english_date() {
        let dt = Local.with_ymd_and_hms(2026, 12, 3, 22, 43, 7).unwrap();
        let state = format_at(dt, ClockFormat::H24);
        assert_eq!(state.time, "22:43:07");
        assert_eq!(state.date, "Thursday, December 3, 2026");
    }

    #[test]
    fn formats_12h_midnight() {
        let dt = Local.with_ymd_and_hms(2026, 1, 1, 0, 5, 0).unwrap();
        let state = format_at(dt, ClockFormat::H12);
        assert_eq!(state.time, "12:05:00 AM");
    }

    #[test]
    fn formats_12h_noon() {
        let dt = Local.with_ymd_and_hms(2026, 1, 1, 12, 5, 0).unwrap();
        let state = format_at(dt, ClockFormat::H12);
        assert_eq!(state.time, "12:05:00 PM");
    }
}
