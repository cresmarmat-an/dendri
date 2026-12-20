/*!
    Claude Code's usage limits, from two places. Its `get_usage` control
    request answers with every plan window (5-hour, weekly and per model), as
    a percent used and an ISO 8601 reset time, the same numbers its `/usage`
    command shows. During a run its `rate_limit_event` names only the window
    that limits the account right now, and its share used, 0 to 1, comes only
    with some events, so it is kept for warnings between checks.
*/

use std::time::{Duration, UNIX_EPOCH};

use serde_json::Value;

use super::{capitalized, from_percent, parse_time, Usage, UsageReading, UsageState, NEAR_LIMIT};

/// Why there is nothing to show when Claude Code says its plan limits do not apply.
const NO_PLAN_LIMITS: &str =
    "No plan limits to show. They appear when Claude Code is signed in with a Claude plan; an API key has none.";

/// The plan windows of a `get_usage` answer, in the order they are shown.
const WINDOWS: [&str; 5] = [
    "five_hour",
    "seven_day",
    "seven_day_opus",
    "seven_day_sonnet",
    "seven_day_oauth_apps",
];

/** Reads the `rate_limit_info` of a Claude Code `rate_limit_event`. Its status
is `allowed`, `allowed_warning` past a warning threshold or `rejected` at the
limit; `utilization` and `resetsAt` (unix seconds) come when the server sent them. */
pub fn from_claude_event(info: &Value) -> Option<Usage> {
    let status = info.get("status").and_then(Value::as_str)?;
    let used = info
        .get("utilization")
        .and_then(Value::as_f64)
        .map(|share| share.max(0.0) as f32);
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
        .filter(|seconds| *seconds > 0)
        .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds));
    Some(Usage {
        limit,
        used,
        resets_at,
        state,
    })
}

/** Reads the answer to a `get_usage` control request: the `response` object
of its `control_response`. An error answer is the CLI's own message. */
pub fn from_claude_usage(response: &Value) -> Result<UsageReading, String> {
    if response.get("subtype").and_then(Value::as_str) == Some("error") {
        let message = response
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("it refused the request");
        return Err(message.to_owned());
    }
    let answer = response
        .get("response")
        .ok_or("its answer had no usage in it")?;
    let available = answer
        .get("rate_limits_available")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let windows = answer.get("rate_limits").filter(|value| value.is_object());
    let Some(windows) = windows.filter(|_| available) else {
        return Ok(UsageReading::NoLimits(NO_PLAN_LIMITS.to_owned()));
    };
    let mut limits: Vec<Usage> = WINDOWS
        .iter()
        .filter_map(|kind| window(windows.get(*kind)?, limit_name(kind)))
        .collect();
    let per_model = windows.get("model_scoped").and_then(Value::as_array);
    limits.extend(per_model.into_iter().flatten().filter_map(|scoped| {
        let model = scoped.get("display_name").and_then(Value::as_str)?;
        window(scoped, format!("weekly {model} limit"))
    }));
    limits.extend(extra_usage(windows));
    let plan = answer
        .get("subscription_type")
        .and_then(Value::as_str)
        .filter(|plan| !plan.is_empty())
        .map(|plan| format!("{} plan", capitalized(plan)));
    Ok(UsageReading::Limits {
        plan,
        limits,
        note: None,
    })
}

/** One window: `utilization` is a percent used, 0 to 100, and decides whether
the limit is reached; `utilization_precise` is the same to one decimal, shown
when there. A window the server sent as null is left out. */
fn window(value: &Value, limit: String) -> Option<Usage> {
    if !value.is_object() {
        return None;
    }
    let utilization = value.get("utilization").and_then(Value::as_f64);
    let shown = value
        .get("utilization_precise")
        .and_then(Value::as_f64)
        .or(utilization);
    let resets_at = value
        .get("resets_at")
        .and_then(Value::as_str)
        .and_then(parse_time);
    let mut usage = Usage::from_share(limit, shown.map(from_percent), resets_at);
    usage.state = match utilization {
        Some(percent) if percent >= 100.0 => UsageState::Reached,
        _ => usage.state.min(UsageState::Near),
    };
    Some(usage)
}

/** Extra usage bought on top of the plan, when it is on: the share of the
monthly cap spent, from the credits used and the cap. */
fn extra_usage(windows: &Value) -> Option<Usage> {
    let extra = windows.get("extra_usage")?;
    if extra.get("is_enabled").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let used = extra.get("used_credits").and_then(Value::as_f64);
    let cap = extra.get("monthly_limit").and_then(Value::as_f64);
    let share = match (used, cap) {
        (Some(used), Some(cap)) if cap > 0.0 => Some((used / cap).max(0.0) as f32),
        _ => None,
    };
    Some(Usage::from_share(
        "monthly extra usage".to_owned(),
        share,
        None,
    ))
}

/// A Claude limit's name in words: `five_hour` is the 5-hour limit, `seven_day` the weekly one.
fn limit_name(kind: &str) -> String {
    match kind {
        "five_hour" => "5-hour limit".to_owned(),
        "seven_day" => "weekly limit".to_owned(),
        "seven_day_opus" => "weekly Opus limit".to_owned(),
        "seven_day_sonnet" => "weekly Sonnet limit".to_owned(),
        "seven_day_oauth_apps" => "weekly limit for other apps".to_owned(),
        "seven_day_overage_included" => "weekly limit with extra usage".to_owned(),
        "overage" => "extra usage".to_owned(),
        other => format!("{} limit", other.replace('_', " ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn every_plan_window_is_read_with_its_reset() {
        let reading = from_claude_usage(&json!({
            "subtype": "success",
            "request_id": "dendri-usage",
            "response": {
                "subscription_type": "max",
                "rate_limits_available": true,
                "rate_limits": {
                    "five_hour": { "utilization": 42.0, "utilization_precise": 41.6, "resets_at": "2026-12-20T15:00:00+08:00" },
                    "seven_day": { "utilization": 100.0, "utilization_precise": 99.9, "resets_at": "2026-12-24T00:00:00Z" },
                    "seven_day_opus": null,
                    "seven_day_sonnet": { "utilization": null, "resets_at": null },
                    "model_scoped": [{ "display_name": "Fable", "utilization": 85.0, "resets_at": null }],
                    "extra_usage": { "is_enabled": true, "monthly_limit": 50.0, "used_credits": 10.0, "utilization": null }
                }
            }
        }))
        .unwrap();
        let UsageReading::Limits { plan, limits, .. } = &reading else {
            panic!("expected limits, got {reading:?}");
        };
        assert_eq!(plan.as_deref(), Some("Max plan"));
        let names: Vec<&str> = limits.iter().map(|limit| limit.limit.as_str()).collect();
        assert_eq!(
            names,
            [
                "5-hour limit",
                "weekly limit",
                "weekly Sonnet limit",
                "weekly Fable limit",
                "monthly extra usage"
            ]
        );
        let five_hour = &limits[0];
        assert!((five_hour.used.unwrap() - 0.416).abs() < 1e-6);
        assert_eq!(five_hour.state, UsageState::Fine);
        assert_eq!(
            five_hour.resets_at,
            Some(UNIX_EPOCH + Duration::from_secs(1_797_750_000))
        );
        // Reached is decided by `utilization`, though the shown share reads just under all of it.
        assert_eq!(limits[1].state, UsageState::Reached);
        assert!(limits[2].used.is_none() && limits[2].resets_at.is_none());
        assert_eq!(limits[3].state, UsageState::Near);
        assert!((limits[4].used.unwrap() - 0.2).abs() < 1e-6);
    }

    #[test]
    fn no_plan_and_errors_say_why() {
        let api_key = from_claude_usage(&json!({
            "subtype": "success",
            "response": { "subscription_type": null, "rate_limits_available": false, "rate_limits": null }
        }))
        .unwrap();
        assert_eq!(api_key, UsageReading::NoLimits(NO_PLAN_LIMITS.to_owned()));
        assert_eq!(
            from_claude_usage(&json!({ "subtype": "error", "error": "Unknown subtype" })),
            Err("Unknown subtype".to_owned())
        );
        assert!(from_claude_usage(&json!({ "subtype": "success" })).is_err());
    }
}
