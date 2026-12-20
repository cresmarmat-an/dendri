/*!
    How much of a usage limit a provider says has been used. Only what the
    provider itself reports is kept: Claude Code's rate-limit events, and the
    rate-limit headers the Anthropic and OpenAI APIs send with each reply.
    Nothing is estimated, so a provider that reports nothing shows nothing.
*/

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::HeaderMap;
use serde_json::Value;

/// Used at or past this share of a limit counts as close to it.
pub const NEAR_LIMIT: f32 = 0.8;

/// How close a limit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    /// How long until the limit resets, from now.
    pub fn resets_in(&self) -> Option<Duration> {
        self.resets_at
            .map(|at| at.duration_since(SystemTime::now()).unwrap_or_default())
    }
}

/** Reads the `rate_limit_info` of a Claude Code `rate_limit_event`. Its status
is `allowed`, `allowed_warning` past a warning threshold or `rejected` at the
limit; `utilization` and `resetsAt` (unix seconds) come when the server sent them. */
pub fn from_claude_event(info: &Value) -> Option<Usage> {
    let status = info.get("status").and_then(Value::as_str)?;
    let used = info
        .get("utilization")
        .and_then(Value::as_f64)
        .map(|share| share as f32);
    let state = match status {
        "rejected" => UsageState::Reached,
        "allowed_warning" => UsageState::Near,
        _ if used.is_some_and(|share| share >= NEAR_LIMIT) => UsageState::Near,
        _ => UsageState::Fine,
    };
    let limit = info
        .get("rateLimitType")
        .and_then(Value::as_str)
        .map_or_else(|| "usage limit".to_owned(), limit_name);
    let resets_at = info
        .get("resetsAt")
        .and_then(Value::as_u64)
        .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds));
    Some(Usage {
        limit,
        used,
        resets_at,
        state,
    })
}

/// A Claude limit's name in words: `five_hour` is the 5-hour limit, `seven_day` the weekly one.
fn limit_name(kind: &str) -> String {
    match kind {
        "five_hour" => "5-hour limit".to_owned(),
        "seven_day" => "weekly limit".to_owned(),
        other => format!("{} limit", other.replace('_', " ")),
    }
}

/** Reads the Anthropic API's `anthropic-ratelimit-*` headers. Of the request
and token limits, the one with the larger share used is the one reported. */
pub fn from_anthropic_headers(headers: &HeaderMap) -> Option<Usage> {
    ["requests", "tokens", "input-tokens", "output-tokens"]
        .iter()
        .filter_map(|kind| {
            let read = |part: &str| header(headers, &format!("anthropic-ratelimit-{kind}-{part}"));
            let used = share_used(read("limit")?, read("remaining")?)?;
            let resets_at = read("reset").and_then(parse_utc);
            Some((kind, used, resets_at))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(kind, used, resets_at)| api_usage(kind, used, resets_at))
}

/** Reads the OpenAI API's `x-ratelimit-*` headers, whose resets are lengths
of time such as `6m0s`. */
pub fn from_openai_headers(headers: &HeaderMap, now: SystemTime) -> Option<Usage> {
    ["requests", "tokens"]
        .iter()
        .filter_map(|kind| {
            let used = share_used(
                header(headers, &format!("x-ratelimit-limit-{kind}"))?,
                header(headers, &format!("x-ratelimit-remaining-{kind}"))?,
            )?;
            let resets_at = header(headers, &format!("x-ratelimit-reset-{kind}"))
                .and_then(parse_span)
                .map(|span| now + span);
            Some((kind, used, resets_at))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(kind, used, resets_at)| api_usage(kind, used, resets_at))
}

fn api_usage(kind: &str, used: f32, resets_at: Option<SystemTime>) -> Usage {
    let state = if used >= 1.0 {
        UsageState::Reached
    } else if used >= NEAR_LIMIT {
        UsageState::Near
    } else {
        UsageState::Fine
    };
    Usage {
        limit: format!("{} limit", kind.replace('-', " ")),
        used: Some(used),
        resets_at,
        state,
    }
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok().map(str::trim)
}

/// The share used, from a limit and what remains of it.
fn share_used(limit: &str, remaining: &str) -> Option<f32> {
    let limit: f64 = limit.parse().ok()?;
    let remaining: f64 = remaining.parse().ok()?;
    if limit <= 0.0 {
        return None;
    }
    Some(((limit - remaining) / limit).clamp(0.0, 1.0) as f32)
}

/// A UTC time such as `2026-12-20T07:00:00Z`, as the Anthropic API writes it.
fn parse_utc(text: &str) -> Option<SystemTime> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let mut date = date.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
    // Fractions of a second do not matter for a reset time.
    let time = time.split('.').next()?;
    let mut time = time.splitn(3, ':').map(str::parse::<u64>);
    let (hour, minute, second) = (time.next()?.ok()?, time.next()?.ok()?, time.next()?.ok()?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    let days = u64::try_from(days_from_civil(year, month, day)).ok()?;
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second;
    Some(UNIX_EPOCH + Duration::from_secs(seconds))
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

/// A length of time such as `6m0s`, `1.5s` or `20ms`, as the OpenAI API writes it.
fn parse_span(text: &str) -> Option<Duration> {
    let mut total = 0.0_f64;
    let mut number = String::new();
    let mut chars = text.chars().peekable();
    let mut any = false;
    while let Some(character) = chars.next() {
        if character.is_ascii_digit() || character == '.' {
            number.push(character);
            continue;
        }
        let value: f64 = number.parse().ok()?;
        number.clear();
        let seconds = match character {
            'h' => 3_600.0,
            'm' if chars.peek() == Some(&'s') => {
                chars.next();
                0.001
            }
            'm' => 60.0,
            's' => 1.0,
            _ => return None,
        };
        total += value * seconds;
        any = true;
    }
    (any && number.is_empty()).then(|| Duration::from_secs_f64(total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;
    use serde_json::json;

    #[test]
    fn claude_events_give_the_limit_share_and_reset() {
        let usage = from_claude_event(&json!({
            "status": "allowed_warning",
            "rateLimitType": "five_hour",
            "utilization": 0.85,
            "resetsAt": 1_800_000_000_u64,
        }))
        .unwrap();
        assert_eq!(usage.limit, "5-hour limit");
        assert_eq!(usage.state, UsageState::Near);
        assert_eq!(usage.used, Some(0.85));
        assert_eq!(
            usage.resets_at,
            Some(UNIX_EPOCH + Duration::from_secs(1_800_000_000))
        );
        let refused = from_claude_event(&json!({ "status": "rejected" })).unwrap();
        assert_eq!(refused.state, UsageState::Reached);
        assert_eq!(refused.limit, "usage limit");
        assert!(refused.used.is_none() && refused.resets_at.is_none());
        let fine = from_claude_event(&json!({ "status": "allowed", "utilization": 0.2 })).unwrap();
        assert_eq!(fine.state, UsageState::Fine);
        assert!(from_claude_event(&json!({})).is_none());
    }

    #[test]
    fn api_headers_report_the_tightest_limit() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000);
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("anthropic-ratelimit-requests-limit", "50"),
            ("anthropic-ratelimit-requests-remaining", "45"),
            ("anthropic-ratelimit-tokens-limit", "1000"),
            ("anthropic-ratelimit-tokens-remaining", "100"),
            ("anthropic-ratelimit-tokens-reset", "1970-01-01T00:20:00Z"),
        ] {
            headers.insert(name, HeaderValue::from_static(value));
        }
        let usage = from_anthropic_headers(&headers).unwrap();
        assert_eq!(usage.limit, "tokens limit");
        assert_eq!(usage.state, UsageState::Near);
        assert_eq!(
            usage.resets_at,
            Some(UNIX_EPOCH + Duration::from_secs(1_200))
        );

        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("x-ratelimit-limit-requests", "100"),
            ("x-ratelimit-remaining-requests", "0"),
            ("x-ratelimit-reset-requests", "6m0s"),
        ] {
            headers.insert(name, HeaderValue::from_static(value));
        }
        let usage = from_openai_headers(&headers, now).unwrap();
        assert_eq!(usage.state, UsageState::Reached);
        assert_eq!(usage.resets_at, Some(now + Duration::from_secs(360)));
        assert!(from_openai_headers(&HeaderMap::new(), now).is_none());
    }

    #[test]
    fn times_and_spans_parse() {
        assert_eq!(
            parse_utc("2026-12-20T07:00:00Z"),
            Some(UNIX_EPOCH + Duration::from_secs(1_797_750_000))
        );
        assert_eq!(
            parse_utc("2026-12-20T07:00:00.5Z"),
            parse_utc("2026-12-20T07:00:00Z")
        );
        assert!(parse_utc("yesterday").is_none());
        assert_eq!(parse_span("1h2m3s"), Some(Duration::from_secs(3_723)));
        assert_eq!(parse_span("20ms"), Some(Duration::from_millis(20)));
        assert_eq!(parse_span("1.5s"), Some(Duration::from_millis(1_500)));
        assert!(parse_span("soon").is_none());
        assert!(parse_span("5").is_none());
    }
}
