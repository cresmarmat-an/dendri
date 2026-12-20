/*!
    Usage limits exactly as each provider reports them. Nothing is estimated:
    a limit the provider says nothing about is left out, and a provider with
    no way to report its limits says so instead of showing a guess.

    Each source has its own file: `claude` reads Claude Code's `get_usage`
    answer and its rate-limit events, `codex` the Codex app server's
    `account/rateLimits/read` answer, `antigravity` the report of
    `agy usage --json`, and `api_headers` the rate-limit headers an API sends
    with each reply.
*/

mod antigravity;
mod api_headers;
mod claude;
mod codex;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub use antigravity::from_antigravity_report;
pub use api_headers::{from_anthropic_headers, from_openai_headers};
pub use claude::{from_claude_event, from_claude_usage};
pub use codex::from_codex_rate_limits;

/// Used at or past this share of a limit counts as close to it.
pub const NEAR_LIMIT: f32 = 0.8;

/// How close a limit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum UsageState {
    Fine,
    /// Close to the limit; requests still go through.
    Near,
    /// At the limit; requests are refused until it resets.
    Reached,
}

/// One limit as the provider last reported it.
#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    /// Which limit, in words, such as "5-hour limit".
    pub limit: String,
    /// Share of the limit used, 0 to 1, when the provider says.
    pub used: Option<f32>,
    /// When the limit resets, when the provider says.
    pub resets_at: Option<SystemTime>,
    pub state: UsageState,
}

impl Usage {
    /// A limit whose state follows from the share used: reached at all of it, close from `NEAR_LIMIT`.
    pub fn from_share(limit: String, used: Option<f32>, resets_at: Option<SystemTime>) -> Self {
        let state = match used {
            Some(share) if share >= 1.0 => UsageState::Reached,
            Some(share) if share >= NEAR_LIMIT => UsageState::Near,
            _ => UsageState::Fine,
        };
        Self {
            limit,
            used,
            resets_at,
            state,
        }
    }

    /// How long until the limit resets, from now.
    pub fn resets_in(&self) -> Option<Duration> {
        self.resets_at
            .map(|at| at.duration_since(SystemTime::now()).unwrap_or_default())
    }
}

/// Where a provider's usage limits come from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum UsageSource {
    /// It has no way to report them.
    #[default]
    None,
    /// They come with each reply, such as an API's rate-limit headers.
    Replies,
    /// Its program can be asked for them at any time.
    Asked,
}

/// What a provider said about its limits when asked.
#[derive(Debug, Clone, PartialEq)]
pub enum UsageReading {
    Limits {
        /// The plan the account is on, in words, when the provider says.
        plan: Option<String>,
        /// Every limit it reported, in the order it reported them.
        limits: Vec<Usage>,
        /// Anything else it reported that bears on the limits, such as credits left.
        note: Option<String>,
    },
    /// It answered but has no limits to show, and why, in plain words.
    NoLimits(String),
}

impl UsageReading {
    /// A reading of a single limit, such as one that came with a reply.
    pub fn single(usage: Usage) -> Self {
        Self::Limits {
            plan: None,
            limits: vec![usage],
            note: None,
        }
    }

    /// The limits reported, none when there are none to show.
    pub fn limits(&self) -> &[Usage] {
        match self {
            Self::Limits { limits, .. } => limits,
            Self::NoLimits(_) => &[],
        }
    }

    /// The limit closest to stopping the user.
    pub fn tightest(&self) -> Option<&Usage> {
        tightest(self.limits())
    }

    /** Puts a limit that came with a reply in place of the one of the same
    name, or adds it, so the reading stays current between checks. */
    pub fn update(&mut self, usage: Usage) {
        match self {
            Self::Limits { limits, .. } => {
                match limits.iter_mut().find(|known| known.limit == usage.limit) {
                    Some(known) => *known = merged(known, usage),
                    None => limits.push(usage),
                }
            }
            Self::NoLimits(_) => *self = Self::single(usage),
        }
    }
}

/// The limit closest to stopping the user: the worst state, then the largest share used.
pub fn tightest(limits: &[Usage]) -> Option<&Usage> {
    limits.iter().max_by(|a, b| {
        a.state.cmp(&b.state).then(
            a.used
                .unwrap_or_default()
                .total_cmp(&b.used.unwrap_or_default()),
        )
    })
}

/// A limit's new report, keeping the share and reset of the old one when the new one leaves them out.
fn merged(old: &Usage, new: Usage) -> Usage {
    Usage {
        used: new.used.or(old.used),
        resets_at: new.resets_at.or(old.resets_at),
        ..new
    }
}

/// A share in percent, 0 to 100, as a share of 1.
fn from_percent(percent: f64) -> f32 {
    (percent / 100.0).max(0.0) as f32
}

/// A unix time in seconds; zero or less means the provider gave none.
fn from_unix(seconds: i64) -> Option<SystemTime> {
    u64::try_from(seconds)
        .ok()
        .filter(|seconds| *seconds > 0)
        .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds))
}

/** A limit's name from the length of its window: 300 minutes is the 5-hour
limit and a week the weekly one. */
fn window_name(minutes: u64) -> String {
    const HOUR: u64 = 60;
    const DAY: u64 = 24 * HOUR;
    const WEEK: u64 = 7 * DAY;
    match minutes {
        0 => "usage limit".to_owned(),
        DAY => "daily limit".to_owned(),
        WEEK => "weekly limit".to_owned(),
        minutes if minutes % DAY == 0 => format!("{}-day limit", minutes / DAY),
        minutes if minutes % HOUR == 0 => format!("{}-hour limit", minutes / HOUR),
        minutes => format!("{minutes}-minute limit"),
    }
}

/// A word with its first letter in capitals, for plan names such as "pro".
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/** An ISO 8601 time such as `2026-12-20T07:00:00Z` or
`2026-12-20T15:00:00.25+08:00`. A time at or before 1970 means none. */
fn parse_time(text: &str) -> Option<SystemTime> {
    let (date, rest) = text.trim().split_once(['T', ' '])?;
    let (clock, offset_seconds) = split_offset(rest)?;
    let mut date = date.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
    // Fractions of a second do not matter for a reset time.
    let clock = clock.split('.').next()?;
    let mut clock = clock.splitn(3, ':').map(str::parse::<i64>);
    let (hour, minute, second) = (
        clock.next()?.ok()?,
        clock.next()?.ok()?,
        clock.next()?.ok()?,
    );
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    from_unix(days * 86_400 + hour * 3_600 + minute * 60 + second - offset_seconds)
}

/// The clock part of a time and its offset from UTC in seconds: `Z`, `+08:00` or `-0500`.
fn split_offset(rest: &str) -> Option<(&str, i64)> {
    if let Some(clock) = rest.strip_suffix(['Z', 'z']) {
        return Some((clock, 0));
    }
    let sign_at = rest.rfind(['+', '-'])?;
    let (clock, offset) = rest.split_at(sign_at);
    let sign = if offset.starts_with('-') { -1 } else { 1 };
    let digits: String = offset[1..].chars().filter(char::is_ascii_digit).collect();
    if digits.len() != 4 {
        return None;
    }
    let hours: i64 = digits[..2].parse().ok()?;
    let minutes: i64 = digits[2..].parse().ok()?;
    Some((clock, sign * (hours * 3_600 + minutes * 60)))
}

/// Days from 1970-01-01 to a date in the proleptic Gregorian calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_parse_with_any_offset() {
        let utc = UNIX_EPOCH + Duration::from_secs(1_797_750_000);
        assert_eq!(parse_time("2026-12-20T07:00:00Z"), Some(utc));
        assert_eq!(parse_time("2026-12-20T07:00:00.5Z"), Some(utc));
        assert_eq!(parse_time("2026-12-20T15:00:00+08:00"), Some(utc));
        assert_eq!(parse_time("2026-12-20T02:00:00.123456-05:00"), Some(utc));
        assert_eq!(parse_time("2026-12-20T07:00:00+0000"), Some(utc));
        assert!(parse_time("1970-01-01T00:00:00Z").is_none());
        assert!(parse_time("2026-12-20T07:00:00").is_none());
        assert!(parse_time("yesterday").is_none());
        assert!(parse_time("2026-13-20T07:00:00Z").is_none());
    }

    #[test]
    fn windows_are_named_by_their_length() {
        assert_eq!(window_name(300), "5-hour limit");
        assert_eq!(window_name(10_080), "weekly limit");
        assert_eq!(window_name(1_440), "daily limit");
        assert_eq!(window_name(43_200), "30-day limit");
        assert_eq!(window_name(90), "90-minute limit");
    }

    #[test]
    fn the_tightest_limit_is_the_worst_state_then_the_most_used() {
        let reading = UsageReading::Limits {
            plan: None,
            limits: vec![
                Usage::from_share("5-hour limit".into(), Some(0.9), None),
                Usage::from_share("weekly limit".into(), Some(0.95), None),
                Usage::from_share("weekly Opus limit".into(), Some(1.0), None),
            ],
            note: None,
        };
        assert_eq!(reading.tightest().unwrap().limit, "weekly Opus limit");
        assert_eq!(reading.limits()[0].state, UsageState::Near);
        assert!(UsageReading::NoLimits("none".into()).tightest().is_none());
    }

    #[test]
    fn a_reply_updates_the_limit_of_the_same_name() {
        let reset = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let mut reading = UsageReading::Limits {
            plan: Some("Max plan".into()),
            limits: vec![Usage::from_share(
                "5-hour limit".into(),
                Some(0.5),
                Some(reset),
            )],
            note: None,
        };
        reading.update(Usage {
            limit: "5-hour limit".into(),
            used: None,
            resets_at: None,
            state: UsageState::Near,
        });
        let limit = &reading.limits()[0];
        assert_eq!(limit.state, UsageState::Near);
        assert_eq!((limit.used, limit.resets_at), (Some(0.5), Some(reset)));
        reading.update(Usage::from_share("weekly limit".into(), Some(0.1), None));
        assert_eq!(reading.limits().len(), 2);

        let mut nothing = UsageReading::NoLimits("not signed in".into());
        nothing.update(Usage::from_share("tokens limit".into(), Some(0.2), None));
        assert_eq!(nothing.limits().len(), 1);
    }
}
