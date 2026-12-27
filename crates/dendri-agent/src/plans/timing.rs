/*!
    When something happens, once or again and again, in the user's own time.
    Times are kept as the clock on the wall shows them, so "every day at 8"
    stays 8 when the clocks change.
*/

use chrono::{Datelike, Days, Months, NaiveDate, NaiveDateTime, Weekday};
use dendri_core::tr;
use dendri_desktop::when;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::AgentError;

/// Monday to Friday.
pub const WEEKDAYS: [Weekday; 5] = [
    Weekday::Mon,
    Weekday::Tue,
    Weekday::Wed,
    Weekday::Thu,
    Weekday::Fri,
];
/// Every day, Monday first.
pub const EVERY_DAY: [Weekday; 7] = [
    Weekday::Mon,
    Weekday::Tue,
    Weekday::Wed,
    Weekday::Thu,
    Weekday::Fri,
    Weekday::Sat,
    Weekday::Sun,
];
/// Months looked through for the next one; every date there is comes round within these.
const MOST_MONTHS: u32 = 12 * 200;

/// How often it happens.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    #[default]
    Once,
    /// On these days of the week.
    Days(Vec<Weekday>),
    /// On the same date each month, or the month's last day when it has no such date.
    Monthly,
}

/// The first time, and how often after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timing {
    pub first: NaiveDateTime,
    #[serde(default)]
    pub repeat: Repeat,
}

impl Timing {
    pub fn once(at: NaiveDateTime) -> Self {
        Self {
            first: at,
            repeat: Repeat::Once,
        }
    }

    /// The next time strictly after `after`, or nothing when it is over.
    pub fn next_after(&self, after: NaiveDateTime) -> Option<NaiveDateTime> {
        let time = self.first.time();
        match &self.repeat {
            Repeat::Once => (self.first > after).then_some(self.first),
            Repeat::Days(days) => {
                let from = after.max(self.first).date();
                // The first time counts itself, so a week and a day is always enough.
                (0..=7)
                    .filter_map(|ahead| from.checked_add_days(Days::new(ahead)))
                    .filter(|date| days.contains(&date.weekday()))
                    .map(|date| date.and_time(time))
                    .find(|at| *at > after && *at >= self.first)
            }
            Repeat::Monthly => {
                let whole_years = after.year() - self.first.year();
                let months = whole_years * 12 + after.month0() as i32 - self.first.month0() as i32;
                let start = u32::try_from(months).unwrap_or(0);
                (start..start.saturating_add(MOST_MONTHS))
                    .map_while(|ahead| self.first.checked_add_months(Months::new(ahead)))
                    .find(|at| *at > after)
            }
        }
    }

    pub fn repeats(&self) -> bool {
        self.repeat != Repeat::Once
    }
}

/// When it happens, in the language in use, such as "Today at 3:00 PM" or "Every Friday at 5:00 PM".
pub fn in_words(timing: &Timing, today: NaiveDate) -> String {
    let time = when::clock(timing.first.time());
    match &timing.repeat {
        Repeat::Once => when::moment(timing.first, today),
        Repeat::Monthly => tr!("Every month on day {} at {}", timing.first.day(), time),
        Repeat::Days(days) if EVERY_DAY.iter().all(|day| days.contains(day)) => {
            tr!("Every day at {}", time)
        }
        Repeat::Days(days) if days.as_slice() == WEEKDAYS => {
            tr!("Monday to Friday at {}", time)
        }
        Repeat::Days(days) => {
            let names: Vec<&str> = EVERY_DAY
                .iter()
                .filter(|day| days.contains(day))
                .map(|day| when::weekday(*day))
                .collect();
            tr!("Every {} at {}", names.join(", "), time)
        }
    }
}

/// How the tools describe a time to the model.
pub const AT_DESCRIPTION: &str =
    "The first time, in the user's own time, as YYYY-MM-DDTHH:MM, such as 2027-01-15T15:00.";
/// The form `at` comes in.
pub(crate) const AT_FORMAT: &str = "%Y-%m-%dT%H:%M";
/// Longest part of `at` that is read; seconds and zones after it are left out.
const AT_LENGTH: usize = "2027-01-15T15:00".len();

/// The schema of `repeat`, shared by the tools that take a time.
pub fn repeat_schema() -> Value {
    json!({
        "type": "array",
        "items": { "type": "string", "enum": ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "monthly"] },
        "description": "The days it repeats on, or only \"monthly\" for the same date each month. Leave out for once."
    })
}

/// Reads `at` and `repeat` from a call.
pub fn from_args(tool: &str, args: &Value) -> Result<Timing, AgentError> {
    let bad = |detail: String| AgentError::BadArguments {
        tool: tool.to_owned(),
        detail,
    };
    let at = crate::tool::string(tool, args, "at")?.trim();
    let first = at
        .get(..AT_LENGTH)
        .and_then(|at| NaiveDateTime::parse_from_str(at, AT_FORMAT).ok())
        .ok_or_else(|| {
            bad(format!(
                "`at` is \"{at}\", not a time like 2027-01-15T15:00"
            ))
        })?;
    let names: Vec<&str> = args
        .get("repeat")
        .and_then(Value::as_array)
        .map(|days| days.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let repeat = match names.as_slice() {
        [] => Repeat::Once,
        ["monthly"] => Repeat::Monthly,
        days => Repeat::Days(
            days.iter()
                .map(|day| {
                    day.parse()
                        .map_err(|_| bad(format!("`repeat` has no day called \"{day}\"")))
                })
                .collect::<Result<_, _>>()?,
        ),
    };
    Ok(Timing { first, repeat })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(year, month, day)
            .and_then(|date| date.and_hms_opt(hour, minute, 0))
            .expect("a real time")
    }

    #[test]
    fn once_happens_once() {
        let timing = Timing::once(at(2026, 12, 27, 15, 0));
        assert_eq!(
            timing.next_after(at(2026, 12, 27, 14, 59)),
            Some(at(2026, 12, 27, 15, 0))
        );
        assert_eq!(timing.next_after(at(2026, 12, 27, 15, 0)), None);
        assert!(!timing.repeats());
    }

    #[test]
    fn days_of_the_week_skip_the_rest() {
        // 27 December 2026 is a Sunday.
        let timing = Timing {
            first: at(2026, 12, 27, 9, 0),
            repeat: Repeat::Days(WEEKDAYS.to_vec()),
        };
        assert_eq!(
            timing.next_after(at(2026, 12, 1, 0, 0)),
            Some(at(2026, 12, 28, 9, 0))
        );
        // Friday's is over, so Monday is next.
        assert_eq!(
            timing.next_after(at(2027, 1, 1, 9, 0)),
            Some(at(2027, 1, 4, 9, 0))
        );
        let friday = Timing {
            first: at(2026, 12, 25, 17, 30),
            repeat: Repeat::Days(vec![Weekday::Fri]),
        };
        assert_eq!(
            friday.next_after(at(2026, 12, 25, 17, 30)),
            Some(at(2027, 1, 1, 17, 30))
        );
        let never = Timing {
            first: at(2026, 12, 25, 17, 30),
            repeat: Repeat::Days(Vec::new()),
        };
        assert_eq!(never.next_after(at(2026, 12, 25, 0, 0)), None);
    }

    #[test]
    fn a_month_without_the_date_uses_its_last_day() {
        let timing = Timing {
            first: at(2027, 1, 31, 8, 0),
            repeat: Repeat::Monthly,
        };
        assert_eq!(
            timing.next_after(at(2027, 1, 31, 8, 0)),
            Some(at(2027, 2, 28, 8, 0))
        );
        assert_eq!(
            timing.next_after(at(2027, 2, 28, 8, 0)),
            Some(at(2027, 3, 31, 8, 0))
        );
        assert_eq!(
            timing.next_after(at(2020, 5, 5, 0, 0)),
            Some(at(2027, 1, 31, 8, 0))
        );
    }

    #[test]
    fn a_timing_reads_as_people_say_it() {
        let first = at(2026, 12, 25, 17, 0);
        let today = first.date();
        let words = |repeat| in_words(&Timing { first, repeat }, today);
        let clock = when::clock(first.time());
        assert_eq!(words(Repeat::Once), format!("Today at {clock}"));
        assert_eq!(
            words(Repeat::Monthly),
            format!("Every month on day 25 at {clock}")
        );
        assert_eq!(
            words(Repeat::Days(EVERY_DAY.to_vec())),
            format!("Every day at {clock}")
        );
        assert_eq!(
            words(Repeat::Days(WEEKDAYS.to_vec())),
            format!("Monday to Friday at {clock}")
        );
        assert_eq!(
            words(Repeat::Days(vec![Weekday::Fri, Weekday::Mon])),
            format!("Every Monday, Friday at {clock}")
        );
    }

    #[test]
    fn a_call_names_its_time_and_days() {
        let read = |args: Value| from_args("set_reminder", &args);
        assert_eq!(
            read(json!({ "at": "2026-12-27T15:00:00+08:00" })).expect("a time"),
            Timing::once(at(2026, 12, 27, 15, 0))
        );
        assert_eq!(
            read(json!({ "at": "2026-12-27T15:00", "repeat": ["monday", "friday"] }))
                .expect("a time")
                .repeat,
            Repeat::Days(vec![Weekday::Mon, Weekday::Fri])
        );
        assert_eq!(
            read(json!({ "at": "2026-12-27T15:00", "repeat": ["monthly"] }))
                .expect("a time")
                .repeat,
            Repeat::Monthly
        );
        for bad in [
            json!({}),
            json!({ "at": "tomorrow" }),
            json!({ "at": "2026-13-27T15:00" }),
            json!({ "at": "2026-12-27T15:00", "repeat": ["monthly", "monday"] }),
        ] {
            assert!(read(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_timing_survives_the_settings_file() {
        for repeat in [
            Repeat::Once,
            Repeat::Monthly,
            Repeat::Days(vec![Weekday::Mon, Weekday::Fri]),
        ] {
            let timing = Timing {
                first: at(2026, 12, 27, 9, 0),
                repeat,
            };
            let text = toml::to_string(&timing).expect("it is written");
            assert_eq!(toml::from_str::<Timing>(&text).expect("it is read"), timing);
        }
    }
}
