/*!
    Dates and times in words, in the language in use and the clock the user's
    system shows.
*/

use std::sync::OnceLock;

use chrono::{
    DateTime, Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Weekday,
};
use dendri_core::i18n::t;
use dendri_core::tr;

const MONTHS: [&str; 12] = [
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

/// A moment kept as seconds since 1970, in the user's own time zone.
pub fn local(seconds: i64) -> Option<DateTime<Local>> {
    Local.timestamp_opt(seconds, 0).single()
}

/// "Today", "Yesterday", "Tomorrow" or the date, with the year only when it is another one.
pub fn day(date: NaiveDate, today: NaiveDate) -> String {
    match (date - today).num_days() {
        0 => t("Today").to_owned(),
        -1 => t("Yesterday").to_owned(),
        1 => t("Tomorrow").to_owned(),
        _ => {
            let month = t(MONTHS[date.month0() as usize]);
            if date.year() == today.year() {
                tr!("{} {}", month, date.day())
            } else {
                tr!("{} {}, {}", month, date.day(), date.year())
            }
        }
    }
}

/// The time now in seconds since 1970.
pub fn seconds_now() -> i64 {
    Local::now().timestamp()
}

/// The time now, as the user's clock has it.
pub fn now() -> NaiveDateTime {
    Local::now().naive_local()
}

pub fn today() -> NaiveDate {
    now().date()
}

/// A day and time together, such as "Tomorrow at 3:00 PM".
pub fn moment(at: NaiveDateTime, today: NaiveDate) -> String {
    tr!("{} at {}", day(at.date(), today), clock(at.time()))
}

/// The time the way the user's clock shows it, such as "3:05 PM" or "15:05".
pub fn clock(time: NaiveTime) -> String {
    static LONG_DAY: OnceLock<bool> = OnceLock::new();
    let long_day = *LONG_DAY.get_or_init(crate::this_system::uses_24_hours);
    clock_on(time, long_day)
}

fn clock_on(time: NaiveTime, long_day: bool) -> String {
    let minute = time.minute();
    if long_day {
        return format!("{:02}:{minute:02}", time.hour());
    }
    let (afternoon, hour) = time.hour12();
    let half = if afternoon { "PM" } else { "AM" };
    format!("{hour}:{minute:02} {half}")
}

/// A weekday's name.
pub fn weekday(day: Weekday) -> &'static str {
    t(match day {
        Weekday::Mon => "Monday",
        Weekday::Tue => "Tuesday",
        Weekday::Wed => "Wednesday",
        Weekday::Thu => "Thursday",
        Weekday::Fri => "Friday",
        Weekday::Sat => "Saturday",
        Weekday::Sun => "Sunday",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("a real date")
    }

    #[test]
    fn close_days_have_names_and_others_show_the_date() {
        let today = date(2026, 12, 31);
        assert_eq!(day(today, today), "Today");
        assert_eq!(day(date(2026, 12, 30), today), "Yesterday");
        assert_eq!(day(date(2027, 1, 1), today), "Tomorrow");
        assert_eq!(day(date(2026, 3, 9), today), "March 9");
        assert_eq!(day(date(2027, 1, 2), today), "January 2, 2027");
    }

    #[test]
    fn midnight_and_noon_read_right_on_both_clocks() {
        let time = |hour, minute| NaiveTime::from_hms_opt(hour, minute, 0).expect("a real time");
        assert_eq!(clock_on(time(0, 5), false), "12:05 AM");
        assert_eq!(clock_on(time(12, 0), false), "12:00 PM");
        assert_eq!(clock_on(time(15, 30), false), "3:30 PM");
        assert_eq!(clock_on(time(0, 5), true), "00:05");
        assert_eq!(clock_on(time(15, 30), true), "15:30");
    }
}
