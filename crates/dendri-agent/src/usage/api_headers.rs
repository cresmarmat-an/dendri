// Reads the rate-limit headers the Anthropic and OpenAI APIs send with each reply.

use std::time::{Duration, SystemTime};

use reqwest::header::HeaderMap;

use super::Usage;

/** Reads the Anthropic API's `anthropic-ratelimit-*` headers. Of the request
and token limits, the one with the larger share used is the one reported. */
pub fn from_anthropic_headers(headers: &HeaderMap) -> Option<Usage> {
    ["requests", "tokens", "input-tokens", "output-tokens"]
        .iter()
        .filter_map(|kind| {
            let read = |part: &str| header(headers, &format!("anthropic-ratelimit-{kind}-{part}"));
            let used = share_used(read("limit")?, read("remaining")?)?;
            let resets_at = read("reset").and_then(super::parse_time);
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
    Usage::from_share(
        format!("{} limit", kind.replace('-', " ")),
        Some(used),
        resets_at,
    )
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
    use crate::usage::UsageState;
    use reqwest::header::HeaderValue;
    use std::time::UNIX_EPOCH;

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
    fn spans_parse() {
        assert_eq!(parse_span("1h2m3s"), Some(Duration::from_secs(3_723)));
        assert_eq!(parse_span("20ms"), Some(Duration::from_millis(20)));
        assert_eq!(parse_span("1.5s"), Some(Duration::from_millis(1_500)));
        assert!(parse_span("soon").is_none());
        assert!(parse_span("5").is_none());
    }
}
