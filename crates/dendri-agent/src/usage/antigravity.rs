/*!
    The Antigravity CLI's usage limits, from `agy usage --json` (version
    1.5.22 and later). Models come in groups, such as Gemini models, and each
    group has a 5-hour and a weekly bucket with the share left, 0 to 1, and
    its reset as an ISO 8601 time. A bucket not yet used has no reset, which
    the CLI writes as the start of 1970.
*/

use serde_json::Value;

use super::{parse_time, Usage, UsageReading};

/// What the CLI calls a bucket's share left, before the window is known.
const REMAINING_SUFFIX: &str = " remaining";

/** Reads the printed report: either the command's own `command.data` within
a run result, or its data alone. An error or a failed status is the CLI's
own words. */
pub fn from_antigravity_report(text: &str) -> Result<UsageReading, String> {
    let report: Value = serde_json::from_str(text.trim())
        .map_err(|_| "it did not print a usage report Dendri can read".to_owned())?;
    if let Some(error) = report.get("error").filter(|error| !error.is_null()) {
        let message = error
            .as_str()
            .or_else(|| error.get("message").and_then(Value::as_str))
            .unwrap_or("it reported an error");
        return Err(message.to_owned());
    }
    if let Some(status) = report.get("status").and_then(Value::as_str) {
        if status != "SUCCESS" {
            return Err(format!("it answered {status}"));
        }
    }
    let data = report.pointer("/command/data").unwrap_or(&report);
    let groups = data
        .get("groups")
        .and_then(Value::as_array)
        .ok_or("its report had no quota groups")?;
    let limits = groups
        .iter()
        .flat_map(|group| {
            let group_name = group
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            let buckets = group.get("buckets").and_then(Value::as_array);
            buckets
                .into_iter()
                .flatten()
                .filter_map(move |bucket| limit(group_name, bucket))
        })
        .collect();
    Ok(UsageReading::Limits {
        plan: None,
        limits,
        note: None,
    })
}

/// One bucket, unless it is switched off or says nothing about what is left.
fn limit(group: &str, bucket: &Value) -> Option<Usage> {
    if bucket.get("disabled").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let remaining = bucket.get("remaining_fraction").and_then(Value::as_f64)?;
    let used = (1.0 - remaining).max(0.0) as f32;
    let window = window_name(bucket);
    let limit = if group.is_empty() {
        window
    } else {
        format!("{window} for {group}")
    };
    let resets_at = bucket
        .get("reset_time")
        .and_then(Value::as_str)
        .and_then(parse_time);
    Some(Usage::from_share(limit, Some(used), resets_at))
}

/// A bucket's limit in words, from its window, else from its own name.
fn window_name(bucket: &Value) -> String {
    let text = |key: &str| {
        bucket
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_lowercase()
    };
    match text("window").as_str() {
        "5h" | "5-hour" | "five_hour" => return "5-hour limit".to_owned(),
        "weekly" | "7d" | "week" => return "weekly limit".to_owned(),
        _ => {}
    }
    let name = text("name");
    let name = name.strip_suffix(REMAINING_SUFFIX).unwrap_or(&name).trim();
    match name {
        "" => "usage limit".to_owned(),
        "five hour limit" => "5-hour limit".to_owned(),
        name => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::UsageState;
    use std::time::{Duration, UNIX_EPOCH};

    /// The shape `agy usage --json` prints, as wrapped in a run result.
    const REPORT: &str = r#"{
        "conversation_id": "", "status": "SUCCESS",
        "response": "Gemini Models\tWeekly Limit Remaining\t96%\n",
        "command": { "name": "usage", "data": {
            "description": "Within each group, models share a weekly limit and a 5-hour limit.",
            "groups": [
                { "name": "Gemini Models", "buckets": [
                    { "id": "gemini-weekly", "name": "Weekly Limit Remaining", "window": "weekly", "remaining_fraction": 0.75, "reset_time": "2026-12-24T07:00:00Z" },
                    { "id": "gemini-5h", "name": "Five Hour Limit Remaining", "window": "5h", "remaining_fraction": 0.15, "reset_time": "2026-12-20T07:00:00Z" }
                ]},
                { "name": "Claude and GPT models", "buckets": [
                    { "id": "3p-weekly", "name": "Weekly Limit Remaining", "window": "weekly", "remaining_fraction": 1, "reset_time": "1970-01-01T00:00:00Z" },
                    { "id": "3p-5h", "name": "Five Hour Limit Remaining", "remaining_fraction": 0, "reset_time": "2026-12-20T07:00:00Z" },
                    { "id": "off", "disabled": true, "remaining_fraction": 0 }
                ]}
            ]
        }}
    }"#;

    #[test]
    fn every_group_and_window_is_read() {
        let reading = from_antigravity_report(REPORT).unwrap();
        let names: Vec<&str> = reading
            .limits()
            .iter()
            .map(|limit| limit.limit.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "weekly limit for Gemini Models",
                "5-hour limit for Gemini Models",
                "weekly limit for Claude and GPT models",
                "5-hour limit for Claude and GPT models",
            ]
        );
        let limits = reading.limits();
        assert!((limits[0].used.unwrap() - 0.25).abs() < 1e-6);
        assert_eq!(limits[1].state, UsageState::Near);
        assert_eq!(
            limits[1].resets_at,
            Some(UNIX_EPOCH + Duration::from_secs(1_797_750_000))
        );
        // An unused bucket has no reset yet.
        assert!(limits[2].resets_at.is_none());
        assert_eq!(limits[2].used, Some(0.0));
        assert_eq!(limits[3].state, UsageState::Reached);
    }

    #[test]
    fn bare_data_errors_and_garbage() {
        let bare = r#"{ "groups": [{ "name": "", "buckets": [{ "remaining_fraction": 0.5 }] }] }"#;
        assert_eq!(
            from_antigravity_report(bare).unwrap().limits()[0].limit,
            "usage limit"
        );
        assert_eq!(
            from_antigravity_report(r#"{ "error": { "message": "not signed in" } }"#),
            Err("not signed in".to_owned())
        );
        assert_eq!(
            from_antigravity_report(r#"{ "status": "FAILED" }"#),
            Err("it answered FAILED".to_owned())
        );
        assert!(from_antigravity_report("Gemini Models 81%").is_err());
        assert!(from_antigravity_report("{}").is_err());
    }
}
