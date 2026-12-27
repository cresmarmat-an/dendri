/*!
    Makes out a plain spoken reminder, such as "remind me at 3 to call Mom" or
    "paalalahanan mo ako bukas ng alas otso na uminom ng gamot", so it is set at
    once without a model. The time may come before or after what to remember.
    Anything not understood whole is left to the model.
*/

use chrono::{Datelike, Days, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Weekday};

use super::timing::{Repeat, Timing, EVERY_DAY, WEEKDAYS};

/// A reminder as the user said it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub text: String,
    pub timing: Timing,
}

/// How a reminder is asked for, in English and Filipino, longest first.
const OPENINGS: &[&str] = &[
    "set a reminder for me",
    "pakipaalalahanan mo ako",
    "paalalahanan mo akong",
    "paalalahanan mo ako",
    "ipaalala mo sa akin",
    "pakipaalala sa akin",
    "set a reminder",
    "i-remind mo ako",
    "remind mo ako",
    "remind me",
];
/// Words between the time and what to remember.
const JOINING: &[&str] = &["to", "that", "about", "of", "na", "para"];
/// Words that may stand before a day or a time and say nothing more.
const FILLERS: &[&str] = &["on", "ng", "sa", "the", "by", "this"];

/// Words that only make sense as part of a time.
const TIME_WORDS: &[&str] = &[
    "am", "pm", "a.m.", "p.m.", "at", "today", "tonight", "tomorrow", "every", "daily", "next",
    "bukas", "ngayon", "mamaya", "mamayang", "tuwing", "alas",
];

/// When only a day is named.
const MORNING_HOUR: u32 = 9;
/// When only "tonight" is said.
const EVENING_HOUR: u32 = 20;

const NUMBERS: &[(&str, i64)] = &[
    ("a", 1),
    ("an", 1),
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("six", 6),
    ("seven", 7),
    ("eight", 8),
    ("nine", 9),
    ("ten", 10),
    ("fifteen", 15),
    ("twenty", 20),
    ("thirty", 30),
    ("forty", 40),
    ("fifty", 50),
    ("isang", 1),
    ("dalawang", 2),
    ("tatlong", 3),
    ("limang", 5),
    ("sampung", 10),
    ("tatlumpung", 30),
];
/// Hours as a Filipino clock says them after "alas" or "ala".
const SPANISH_HOURS: &[(&str, u32)] = &[
    ("una", 1),
    ("dos", 2),
    ("tres", 3),
    ("kwatro", 4),
    ("kuwatro", 4),
    ("singko", 5),
    ("sais", 6),
    ("siyete", 7),
    ("otso", 8),
    ("nuwebe", 9),
    ("nueve", 9),
    ("diyes", 10),
    ("onse", 11),
    ("dose", 12),
];
const DAYS: &[(&str, Weekday)] = &[
    ("monday", Weekday::Mon),
    ("tuesday", Weekday::Tue),
    ("wednesday", Weekday::Wed),
    ("thursday", Weekday::Thu),
    ("friday", Weekday::Fri),
    ("saturday", Weekday::Sat),
    ("sunday", Weekday::Sun),
    ("lunes", Weekday::Mon),
    ("martes", Weekday::Tue),
    ("miyerkules", Weekday::Wed),
    ("huwebes", Weekday::Thu),
    ("biyernes", Weekday::Fri),
    ("sabado", Weekday::Sat),
    ("linggo", Weekday::Sun),
];

/// The reminder in `request`, or nothing when a model has to make it out.
pub fn reminder(request: &str, now: NaiveDateTime) -> Option<Said> {
    let request = request.trim().trim_end_matches(['.', '!', '?']);
    let lower = request.to_ascii_lowercase();
    let rest = OPENINGS.iter().find_map(|opening| {
        let rest = lower.strip_prefix(opening)?;
        // ASCII lowercasing keeps every byte's place, so the cut fits the original too.
        (rest.starts_with([' ', ','])).then(|| &request[opening.len()..])
    })?;
    let words: Vec<&str> = rest
        .split_whitespace()
        .filter(|word| *word != ",")
        .collect();
    let plain: Vec<String> = words
        .iter()
        .map(|word| word.trim_matches(',').to_ascii_lowercase())
        .collect();
    // The longest time that opens the rest, else the longest that closes it.
    let opens = (1..words.len())
        .rev()
        .find_map(|end| Some((when(&plain[..end], now)?, end, words.len())));
    let (timing, from, to) = opens.or_else(|| {
        (1..words.len()).find_map(|start| Some((when(&plain[start..], now)?, 0, start)))
    })?;
    // A time word or a loose end beside the time means part of it was not understood.
    let beside = if from == 0 { to - 1 } else { from };
    let loose = &plain[beside];
    if TIME_WORDS.contains(&loose.as_str())
        || weekday(loose).is_some()
        || FILLERS.contains(&loose.as_str())
        || (from == 0 && JOINING.contains(&loose.as_str()))
    {
        return None;
    }
    let mut kept = &words[from..to];
    while kept
        .first()
        .is_some_and(|word| JOINING.contains(&word.to_ascii_lowercase().as_str()))
    {
        kept = &kept[1..];
    }
    let text = kept.join(" ");
    let text = text.trim_matches([',', ' ']);
    (!text.is_empty()).then(|| Said {
        text: text.to_owned(),
        timing,
    })
}

/// The time `words` name and nothing else, such as "every Friday at 5 PM".
pub fn time(words: &str, now: NaiveDateTime) -> Option<Timing> {
    let words: Vec<String> = words
        .trim()
        .trim_end_matches(['.', '!'])
        .split_whitespace()
        .map(|word| word.trim_matches(',').to_ascii_lowercase())
        .filter(|word| !word.is_empty())
        .collect();
    when(&words, now)
}

/// Which half of the day a time is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Half {
    Morning,
    Afternoon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Day {
    Today,
    Tomorrow,
    On(Weekday),
}

/// What a time phrase has said so far.
#[derive(Debug, Default)]
struct Phrase {
    after: Option<TimeDelta>,
    repeat: Option<Vec<Weekday>>,
    day: Option<Day>,
    /// The hour as said, 0 to 23, and the minute.
    clock: Option<(u32, u32)>,
    half: Option<Half>,
    /// The hour to use when none is said.
    usual_hour: Option<u32>,
}

/// The time all of `words` name together, or nothing when any word is something else.
fn when(words: &[String], now: NaiveDateTime) -> Option<Timing> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let mut phrase = Phrase::default();
    let mut rest = words.as_slice();
    while !rest.is_empty() {
        rest = phrase.take(rest)?;
    }
    phrase.timing(now)
}

/// Fills `slot` once; saying the same thing twice means it was not understood.
fn put<T>(slot: &mut Option<T>, value: T) -> Option<()> {
    if slot.is_some() {
        return None;
    }
    *slot = Some(value);
    Some(())
}

impl Phrase {
    /// Takes one thing off the front of `words` and returns the rest.
    fn take<'a, 'b>(&mut self, words: &'a [&'b str]) -> Option<&'a [&'b str]> {
        if let Some((delta, rest)) = wait(words) {
            put(&mut self.after, delta)?;
            return Some(rest);
        }
        if let Some(rest) = self.take_repeat(words)? {
            return Some(rest);
        }
        if let Some(rest) = self.take_day(words)? {
            return Some(rest);
        }
        if let Some(rest) = self.take_half(words)? {
            return Some(rest);
        }
        if let Some((clock, rest)) = clock(words) {
            put(&mut self.clock, (clock.hour, clock.minute))?;
            if let Some(half) = clock.half {
                put(&mut self.half, half)?;
            }
            return Some(rest);
        }
        let (first, rest) = words.split_first()?;
        // A filler has to lead somewhere.
        (FILLERS.contains(first) && !rest.is_empty()).then_some(rest)
    }

    /// "every day", "every Monday and Friday", "araw-araw", "tuwing Lunes".
    fn take_repeat<'a, 'b>(&mut self, words: &'a [&'b str]) -> Option<Option<&'a [&'b str]>> {
        let rest = match words {
            ["daily" | "araw-araw", rest @ ..] => {
                put(&mut self.repeat, EVERY_DAY.to_vec())?;
                return Some(Some(rest));
            }
            ["every" | "tuwing" | "kada", rest @ ..] => rest,
            _ => return Some(None),
        };
        let (first, after) = rest.split_first()?;
        match *first {
            "day" | "araw" => put(&mut self.repeat, EVERY_DAY.to_vec())?,
            "weekday" | "weekdays" => put(&mut self.repeat, WEEKDAYS.to_vec())?,
            "morning" | "umaga" => {
                put(&mut self.repeat, EVERY_DAY.to_vec())?;
                put(&mut self.half, Half::Morning)?;
            }
            "afternoon" | "hapon" | "evening" | "night" | "gabi" => {
                put(&mut self.repeat, EVERY_DAY.to_vec())?;
                put(&mut self.half, Half::Afternoon)?;
                self.usual_hour = Some(EVENING_HOUR);
            }
            _ => {
                let mut days = vec![weekday(first)?];
                let mut after = after;
                loop {
                    after = match after {
                        ["and" | "at", next, rest @ ..] if weekday(next).is_some() => {
                            days.extend(weekday(next));
                            rest
                        }
                        [next, rest @ ..] if weekday(next).is_some() => {
                            days.extend(weekday(next));
                            rest
                        }
                        _ => break,
                    };
                }
                put(&mut self.repeat, days)?;
                return Some(Some(after));
            }
        }
        Some(Some(after))
    }

    /// "today", "tomorrow", "next Friday", "bukas", "mamaya".
    fn take_day<'a, 'b>(&mut self, words: &'a [&'b str]) -> Option<Option<&'a [&'b str]>> {
        let (first, rest) = words.split_first()?;
        match *first {
            "today" | "ngayon" | "ngayong" | "mamaya" | "mamayang" => {
                put(&mut self.day, Day::Today)?;
            }
            "tonight" => {
                put(&mut self.day, Day::Today)?;
                put(&mut self.half, Half::Afternoon)?;
                self.usual_hour = Some(EVENING_HOUR);
            }
            "tomorrow" | "bukas" => put(&mut self.day, Day::Tomorrow)?,
            "next" => {
                let (day, rest) = rest.split_first()?;
                put(&mut self.day, Day::On(weekday(day)?))?;
                return Some(Some(rest));
            }
            day => match weekday(day) {
                Some(day) => put(&mut self.day, Day::On(day))?,
                None => return Some(None),
            },
        }
        Some(Some(rest))
    }

    /// "in the morning", "at night", "ng hapon".
    fn take_half<'a, 'b>(&mut self, words: &'a [&'b str]) -> Option<Option<&'a [&'b str]>> {
        let (half, usual, rest) = match words {
            ["in", "the", "morning", rest @ ..] | ["morning" | "umaga", rest @ ..] => {
                (Half::Morning, MORNING_HOUR, rest)
            }
            ["in", "the", "afternoon", rest @ ..]
            | ["afternoon" | "hapon" | "tanghali", rest @ ..] => (Half::Afternoon, 15, rest),
            ["in", "the", "evening", rest @ ..]
            | ["at", "night", rest @ ..]
            | ["evening" | "night" | "gabi", rest @ ..] => (Half::Afternoon, EVENING_HOUR, rest),
            _ => return Some(None),
        };
        put(&mut self.half, half)?;
        self.usual_hour = Some(usual);
        Some(Some(rest))
    }

    fn timing(self, now: NaiveDateTime) -> Option<Timing> {
        if let Some(after) = self.after {
            let alone = self.repeat.is_none() && self.day.is_none() && self.clock.is_none();
            return (alone && self.half.is_none()).then(|| Timing::once(now + after));
        }
        if let Some(days) = &self.repeat {
            if self.day.is_some() {
                return None;
            }
            let timing = Timing {
                first: now.date().and_time(self.daytime()?),
                repeat: Repeat::Days(days.clone()),
            };
            // Starts at its own first time, so nothing rings for a day it was not asked for.
            let first = timing.next_after(now)?;
            return Some(Timing { first, ..timing });
        }
        let today = now.date();
        let at = match self.day {
            Some(Day::Tomorrow) => next_day(today, 1)?.and_time(self.daytime()?),
            Some(Day::On(day)) => {
                let ahead =
                    (7 + day.num_days_from_monday() - today.weekday().num_days_from_monday()) % 7;
                let date = next_day(today, if ahead == 0 { 7 } else { ahead })?;
                date.and_time(self.daytime()?)
            }
            Some(Day::Today) => self.soonest(now).or_else(|| {
                self.clock
                    .is_none()
                    .then(|| self.daytime().map(|time| today.and_time(time)))
                    .flatten()
                    .filter(|at| *at > now)
            })?,
            None => {
                self.clock?;
                match self.soonest(now) {
                    Some(at) => at,
                    None => next_day(today, 1)?.and_time(self.daytime()?),
                }
            }
        };
        Some(Timing::once(at))
    }

    /// The hours of the day the said clock time can mean.
    fn hours(&self) -> Vec<(u32, u32)> {
        let Some((hour, minute)) = self.clock else {
            return Vec::new();
        };
        let hours = match (hour, self.half) {
            (12, Some(Half::Morning)) => vec![0],
            (1..=11, Some(Half::Afternoon)) => vec![hour + 12],
            (1..=11, None) => vec![hour, hour + 12],
            _ => vec![hour],
        };
        hours.into_iter().map(|hour| (hour, minute)).collect()
    }

    /// The first of those still ahead today.
    fn soonest(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        self.hours()
            .into_iter()
            .filter_map(|(hour, minute)| now.date().and_hms_opt(hour, minute, 0))
            .find(|at| *at > now)
    }

    /** The time on a day that is not today. "At 3" there means the afternoon
    and "at 8" the morning, when people are up. */
    fn daytime(&self) -> Option<NaiveTime> {
        let hours = self.hours();
        let (hour, minute) = match hours.as_slice() {
            [] => (self.usual_hour.unwrap_or(MORNING_HOUR), 0),
            [only] => *only,
            [early, late, ..] => {
                if early.0 >= 7 {
                    *early
                } else {
                    *late
                }
            }
        };
        NaiveTime::from_hms_opt(hour, minute, 0)
    }
}

fn next_day(date: NaiveDate, ahead: u32) -> Option<NaiveDate> {
    date.checked_add_days(Days::new(u64::from(ahead)))
}

fn weekday(word: &str) -> Option<Weekday> {
    DAYS.iter()
        .find(|(name, _)| *name == word)
        .map(|(_, day)| *day)
}

fn number(word: &str) -> Option<i64> {
    word.parse::<u16>().ok().map(i64::from).or_else(|| {
        NUMBERS
            .iter()
            .find(|(name, _)| *name == word)
            .map(|(_, number)| *number)
    })
}

fn unit(word: &str) -> Option<TimeDelta> {
    Some(match word {
        "min" | "mins" | "minute" | "minutes" | "minuto" => TimeDelta::minutes(1),
        "hr" | "hrs" | "hour" | "hours" | "oras" => TimeDelta::hours(1),
        "day" | "days" | "araw" => TimeDelta::days(1),
        "week" | "weeks" => TimeDelta::weeks(1),
        _ => return None,
    })
}

/// "in 20 minutes", "in half an hour", "after 2 hours", "pagkatapos ng 10 minuto".
fn wait<'a, 'b>(words: &'a [&'b str]) -> Option<(TimeDelta, &'a [&'b str])> {
    let rest = match words {
        ["in", "half", "an", "hour", rest @ ..] => return Some((TimeDelta::minutes(30), rest)),
        ["in" | "after", rest @ ..] => rest,
        ["sa", "loob", "ng", rest @ ..]
        | ["pagkatapos" | "pagkaraan", "ng", rest @ ..]
        | ["makalipas", "ang", rest @ ..] => rest,
        _ => return None,
    };
    let (count, rest) = rest.split_first()?;
    let (name, rest) = rest.split_first()?;
    let count = i32::try_from(number(count)?).ok()?;
    let length = unit(name)?.checked_mul(count)?;
    (count > 0).then_some((length, rest))
}

/// A time of day as said.
struct Clock {
    hour: u32,
    minute: u32,
    half: Option<Half>,
}

impl Clock {
    fn new(hour: u32, minute: u32, half: Option<Half>) -> Self {
        Self { hour, minute, half }
    }
}

/** A time of day at the front of `words`: "at 3", "at 3:30 pm", "3pm", "noon",
"alas tres". A bare number needs "at", "ng" or "alas" before it, or it is no time. */
fn clock<'a, 'b>(words: &'a [&'b str]) -> Option<(Clock, &'a [&'b str])> {
    let (led, rest) = match words {
        ["at" | "@" | "ng" | "alas" | "ala", rest @ ..] => (true, rest),
        _ => (false, words),
    };
    let (first, mut rest) = rest.split_first()?;
    match *first {
        "noon" => return Some((Clock::new(12, 0, Some(Half::Afternoon)), rest)),
        "midnight" => return Some((Clock::new(12, 0, Some(Half::Morning)), rest)),
        _ => {}
    }
    if let Some((_, hour)) = SPANISH_HOURS.iter().find(|(name, _)| name == first) {
        return led.then_some((Clock::new(*hour, 0, None), rest));
    }
    let (digits, mut half) = without_half(first);
    if let (None, Some((next, after))) = (half, rest.split_first()) {
        match without_half(next) {
            ("", Some(said)) => {
                half = Some(said);
                rest = after;
            }
            _ if *next == "o'clock" => rest = after,
            _ => {}
        }
    }
    let (hour, minute) = match digits.split_once(':') {
        Some((hour, minute)) if minute.len() == 2 => {
            (hour.parse().ok()?, minute.parse::<u32>().ok()?)
        }
        Some(_) => return None,
        None => (digits.parse().ok()?, 0),
    };
    let sure = led || half.is_some() || digits.contains(':');
    let real = minute < 60 && hour < 24 && (half.is_none() || (1..=12).contains(&hour));
    (sure && real).then_some((Clock::new(hour, minute, half), rest))
}

/// Takes "am" or "pm" off the end of a word.
fn without_half(word: &str) -> (&str, Option<Half>) {
    for (ending, half) in [
        ("a.m.", Half::Morning),
        ("a.m", Half::Morning),
        ("am", Half::Morning),
        ("p.m.", Half::Afternoon),
        ("p.m", Half::Afternoon),
        ("pm", Half::Afternoon),
    ] {
        if let Some(rest) = word.strip_suffix(ending) {
            return (rest, Some(half));
        }
    }
    (word, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sunday 27 December 2026 at 10:15 in the morning.
    fn now() -> NaiveDateTime {
        at(2026, 12, 27, 10, 15)
    }

    fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(year, month, day)
            .and_then(|date| date.and_hms_opt(hour, minute, 0))
            .expect("a real time")
    }

    fn once(request: &str) -> Option<(String, NaiveDateTime)> {
        let said = reminder(request, now())?;
        assert_eq!(said.timing.repeat, Repeat::Once, "{request}");
        Some((said.text, said.timing.first))
    }

    #[test]
    fn the_time_may_come_before_or_after_what_to_remember() {
        let mom = |hour, minute| Some(("call Mom".to_owned(), at(2026, 12, 27, hour, minute)));
        assert_eq!(once("Remind me at 3 to call Mom"), mom(15, 0));
        assert_eq!(once("remind me to call Mom at 3."), mom(15, 0));
        assert_eq!(once("remind me to call Mom at 3:30 pm"), mom(15, 30));
        assert_eq!(once("remind me at 11 to call Mom"), mom(11, 0));
        assert_eq!(once("remind me to call Mom in 20 minutes"), mom(10, 35));
        assert_eq!(once("remind me in half an hour to call Mom"), mom(10, 45));
        assert_eq!(once("remind me in an hour, to call Mom"), mom(11, 15));
        assert_eq!(once("remind me to call Mom tonight"), mom(20, 0));
        assert_eq!(once("set a reminder to call Mom at noon"), mom(12, 0));
        assert_eq!(once("remind me at 15:00 to call Mom"), mom(15, 0));
    }

    #[test]
    fn a_time_that_passed_today_means_the_next_one() {
        assert_eq!(
            once("remind me to stretch at 9 am"),
            Some(("stretch".into(), at(2026, 12, 28, 9, 0)))
        );
        // Said at 5 in the afternoon, "at 3" is tomorrow afternoon, not the middle of the night.
        let evening = reminder("remind me at 3 to stretch", at(2026, 12, 27, 17, 0));
        assert_eq!(
            evening.map(|said| said.timing.first),
            Some(at(2026, 12, 28, 15, 0))
        );
        assert_eq!(once("remind me to stretch today at 9 am"), None);
    }

    #[test]
    fn days_have_names() {
        let expected = |day, hour| Some(("pay rent".to_owned(), at(2026, 12, day, hour, 0)));
        assert_eq!(once("remind me tomorrow to pay rent"), expected(28, 9));
        assert_eq!(once("remind me to pay rent tomorrow at 8"), expected(28, 8));
        assert_eq!(
            once("remind me to pay rent on Tuesday at 2"),
            expected(29, 14)
        );
        // A day named on that day is next week's.
        assert_eq!(
            once("remind me next Sunday to pay rent"),
            Some(("pay rent".into(), at(2027, 1, 3, 9, 0)))
        );
        assert_eq!(
            once("remind me tomorrow in the evening to pay rent"),
            expected(28, 20)
        );
    }

    #[test]
    fn repeating_ones_start_at_their_first_time() {
        let said = reminder("remind me every day at 9 am to drink water", now()).expect("plain");
        assert_eq!(said.text, "drink water");
        assert_eq!(said.timing.first, at(2026, 12, 28, 9, 0));
        assert_eq!(said.timing.repeat, Repeat::Days(EVERY_DAY.to_vec()));
        let said = reminder(
            "remind me to submit hours every Monday and Friday at 4",
            now(),
        )
        .expect("plain");
        assert_eq!(said.timing.first, at(2026, 12, 28, 16, 0));
        assert_eq!(
            said.timing.repeat,
            Repeat::Days(vec![Weekday::Mon, Weekday::Fri])
        );
        let said = reminder("remind me every weekday to stretch", now()).expect("plain");
        assert_eq!(said.timing.repeat, Repeat::Days(WEEKDAYS.to_vec()));
    }

    #[test]
    fn a_time_alone_is_understood() {
        let now = now();
        for words in [
            "every Friday at 5 PM",
            "Every day at 9 am.",
            "tuwing Lunes ng 8 am",
        ] {
            let timing = time(words, now).unwrap_or_else(|| panic!("{words}"));
            assert!(timing.repeats(), "{words}");
        }
        for unclear in ["", "sometime", "every Friday at 5 PM sort it"] {
            assert_eq!(time(unclear, now), None, "{unclear}");
        }
    }

    #[test]
    fn filipino_works_too() {
        assert_eq!(
            once("Paalalahanan mo ako ng alas tres na tawagan si Mama"),
            Some(("tawagan si Mama".into(), at(2026, 12, 27, 15, 0)))
        );
        assert_eq!(
            once("paalalahanan mo ako bukas ng alas otso ng gabi na uminom ng gamot"),
            Some(("uminom ng gamot".into(), at(2026, 12, 28, 20, 0)))
        );
        assert_eq!(
            once("paalalahanan mo ako bukas ng 8 ng umaga na magbayad ng kuryente"),
            Some(("magbayad ng kuryente".into(), at(2026, 12, 28, 8, 0)))
        );
        assert_eq!(
            once("remind mo ako na magluto pagkatapos ng 10 minuto"),
            Some(("magluto".into(), at(2026, 12, 27, 10, 25)))
        );
        assert_eq!(
            once("ipaalala mo sa akin mamayang gabi na maglaba"),
            Some(("maglaba".into(), at(2026, 12, 27, 20, 0)))
        );
        let said = reminder(
            "paalalahanan mo ako tuwing Biyernes ng alas singko na mag-ulat",
            now(),
        )
        .expect("plain");
        assert_eq!(said.timing.first, at(2027, 1, 1, 17, 0));
        assert_eq!(said.text, "mag-ulat");
    }

    #[test]
    fn anything_unclear_goes_to_the_model() {
        for request in [
            "remind me",
            "remind me to call Mom",
            "remind me at 3",
            "remind me when Ana gets home to call her",
            "remind me on the 5th to pay rent",
            "remind me at 25 to stretch",
            "remind me at 3:7 to stretch",
            "remind me at 13 pm to stretch",
            "remind me every day tomorrow to stretch",
            "remind me in 0 minutes to stretch",
            "what did I ask you to remind me at 3 to do",
            "reminders at 3 to stretch",
            "remind me to ask Ana about Sunday at 3",
        ] {
            assert_eq!(reminder(request, now()), None, "{request}");
        }
    }

    #[test]
    fn numbers_that_belong_to_the_task_stay_in_it() {
        assert_eq!(
            once("remind me at 4 to buy 3 eggs"),
            Some(("buy 3 eggs".into(), at(2026, 12, 27, 16, 0)))
        );
        assert_eq!(
            once("remind me to email the 2026 budget to Ana at 4"),
            Some((
                "email the 2026 budget to Ana".into(),
                at(2026, 12, 27, 16, 0)
            ))
        );
    }
}
