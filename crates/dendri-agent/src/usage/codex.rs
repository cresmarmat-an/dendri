/*!
    The Codex CLI's usage limits, from its app server's
    `account/rateLimits/read` answer. Each bucket has a primary and a
    secondary window, each with a whole percent used, its length in minutes
    and its reset as a unix time; `rateLimitsByLimitId` holds every bucket
    and `rateLimits` the main one, kept for older servers.
*/

use serde_json::Value;

use super::{capitalized, from_percent, from_unix, window_name, Usage, UsageReading};

/// The bucket every account has, listed first.
const MAIN_BUCKET: &str = "codex";

/// Reads the `result` of an `account/rateLimits/read` request.
pub fn from_codex_rate_limits(result: &Value) -> UsageReading {
    let buckets = buckets(result);
    let named = buckets.len() > 1;
    let limits = buckets
        .iter()
        .flat_map(|(id, bucket)| {
            let prefix = named.then(|| bucket_name(id, bucket));
            [
                ("primary", "short-term limit"),
                ("secondary", "long-term limit"),
            ]
            .into_iter()
            .filter_map(move |(key, unnamed)| {
                let window = bucket.get(key).filter(|window| window.is_object())?;
                let mut usage = limit(window, unnamed);
                if let Some(prefix) = &prefix {
                    usage.limit = format!("{prefix} {}", usage.limit);
                }
                Some(usage)
            })
        })
        .collect();
    let main = buckets.first().map(|(_, bucket)| *bucket);
    UsageReading::Limits {
        plan: main.and_then(plan),
        limits,
        note: main.and_then(credits),
    }
}

/// Every bucket with its id, the main one first; the single `rateLimits` view when there is no map.
fn buckets(result: &Value) -> Vec<(String, &Value)> {
    let mut buckets: Vec<(String, &Value)> = result
        .get("rateLimitsByLimitId")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter(|(_, bucket)| bucket.is_object())
                .map(|(id, bucket)| (id.clone(), bucket))
                .collect()
        })
        .unwrap_or_default();
    if buckets.is_empty() {
        if let Some(single) = result.get("rateLimits").filter(|value| value.is_object()) {
            buckets.push((MAIN_BUCKET.to_owned(), single));
        }
    }
    buckets.sort_by_key(|(id, _)| (id != MAIN_BUCKET, id.clone()));
    buckets
}

/// What a bucket is called: its own name, else its id.
fn bucket_name(id: &str, bucket: &Value) -> String {
    bucket
        .get("limitName")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(id)
        .trim()
        .to_owned()
}

/// One window. Its name comes from its length when the server gives it.
fn limit(window: &Value, unnamed: &str) -> Usage {
    let used = window
        .get("usedPercent")
        .and_then(Value::as_f64)
        .map(from_percent);
    let name = window
        .get("windowDurationMins")
        .and_then(Value::as_u64)
        .map_or_else(|| unnamed.to_owned(), window_name);
    let resets_at = window
        .get("resetsAt")
        .and_then(Value::as_i64)
        .and_then(from_unix);
    Usage::from_share(name, used, resets_at)
}

/// The account's plan in words, such as "Plus plan".
fn plan(bucket: &Value) -> Option<String> {
    let plan = bucket.get("planType").and_then(Value::as_str)?;
    (plan != "unknown").then(|| format!("{} plan", capitalized(&plan.replace('_', " "))))
}

/// Credits that pay for use past the limits, when the account has them.
fn credits(bucket: &Value) -> Option<String> {
    let credits = bucket.get("credits")?;
    if credits.get("hasCredits").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    if credits.get("unlimited").and_then(Value::as_bool) == Some(true) {
        return Some("Unlimited credits.".to_owned());
    }
    let balance = credits.get("balance").and_then(Value::as_str)?.trim();
    (!balance.is_empty()).then(|| format!("Credits left: {balance}."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::UsageState;
    use serde_json::json;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn both_windows_are_read_with_their_names_and_resets() {
        let reading = from_codex_rate_limits(&json!({
            "rateLimits": {
                "limitId": "codex",
                "planType": "plus",
                "primary": { "usedPercent": 83, "windowDurationMins": 300, "resetsAt": 1_800_000_000_i64 },
                "secondary": { "usedPercent": 12, "windowDurationMins": 10_080, "resetsAt": 1_800_400_000_i64 },
                "credits": { "hasCredits": true, "unlimited": false, "balance": "42" }
            },
            "rateLimitsByLimitId": null
        }));
        let UsageReading::Limits { plan, limits, note } = &reading else {
            panic!("expected limits, got {reading:?}");
        };
        assert_eq!(plan.as_deref(), Some("Plus plan"));
        assert_eq!(note.as_deref(), Some("Credits left: 42."));
        assert_eq!(limits[0].limit, "5-hour limit");
        assert_eq!(limits[0].state, UsageState::Near);
        assert!((limits[0].used.unwrap() - 0.83).abs() < 1e-6);
        assert_eq!(
            limits[0].resets_at,
            Some(UNIX_EPOCH + Duration::from_secs(1_800_000_000))
        );
        assert_eq!(limits[1].limit, "weekly limit");
        assert_eq!(limits[1].state, UsageState::Fine);
    }

    #[test]
    fn several_buckets_are_named_and_the_main_one_comes_first() {
        let reading = from_codex_rate_limits(&json!({
            "rateLimits": { "primary": { "usedPercent": 1 } },
            "rateLimitsByLimitId": {
                "other": { "limitName": "GPT-5.5 Spark", "primary": { "usedPercent": 100, "windowDurationMins": 300 } },
                "codex": { "limitName": "Codex", "planType": "unknown", "primary": { "usedPercent": 5 }, "secondary": null }
            }
        }));
        let names: Vec<&str> = reading
            .limits()
            .iter()
            .map(|limit| limit.limit.as_str())
            .collect();
        assert_eq!(
            names,
            ["Codex short-term limit", "GPT-5.5 Spark 5-hour limit"]
        );
        assert_eq!(reading.limits()[1].state, UsageState::Reached);
        assert!(reading.limits()[0].resets_at.is_none());
        let UsageReading::Limits { plan, .. } = &reading else {
            unreachable!()
        };
        assert!(plan.is_none());
    }

    #[test]
    fn an_empty_answer_has_no_limits() {
        assert!(from_codex_rate_limits(&json!({})).limits().is_empty());
    }
}
