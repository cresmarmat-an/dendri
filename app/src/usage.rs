/*!
    Usage limits in words: the line Settings, Models shows for each provider,
    and the warning Dendri gives when a limit is close or reached. Only what a
    provider reported is said; nothing is estimated.
*/

use std::time::{Duration, SystemTime};

use dendri_agent::{Usage, UsageState};

/// A provider's last report and when it came.
#[derive(Debug, Clone, PartialEq)]
pub struct Reported {
    pub usage: Usage,
    pub at: SystemTime,
}

/// What Settings, Models says about one provider's limits.
pub fn summary(reports_usage: bool, reported: Option<&Reported>, now: SystemTime) -> String {
    if !reports_usage {
        return "Not reported by this program.".to_owned();
    }
    let Some(reported) = reported else {
        return "Shows after your next request with it.".to_owned();
    };
    let usage = &reported.usage;
    let mut line = capitalized(&usage.limit);
    match (usage.state, usage.used) {
        (UsageState::Reached, _) => line.push_str(": reached"),
        (_, Some(used)) => line.push_str(&format!(": {} used", percent(used))),
        (UsageState::Near, None) => line.push_str(": close to the limit"),
        (UsageState::Fine, None) => line.push_str(": not close"),
    }
    if let Some(left) = reset_left(usage, now) {
        line.push_str(&format!(", resets in {}", span(left)));
    }
    let age = now.duration_since(reported.at).unwrap_or_default();
    line.push_str(&format!(" (as of {}).", ago(age)));
    line
}

/** The warning for a limit that is close or reached, naming the provider, or
nothing while the limit is not close. */
pub fn warning(provider: &str, usage: &Usage, now: SystemTime) -> Option<String> {
    let mut line = match (usage.state, usage.used) {
        (UsageState::Fine, _) => return None,
        (UsageState::Reached, _) => format!("You've reached your {provider} {}.", usage.limit),
        (UsageState::Near, Some(used)) => format!(
            "You've used {} of your {provider} {}.",
            percent(used),
            usage.limit
        ),
        (UsageState::Near, None) => format!("You're close to your {provider} {}.", usage.limit),
    };
    if let Some(left) = reset_left(usage, now) {
        line.push_str(&format!(" It resets in {}.", span(left)));
    }
    Some(line)
}

fn reset_left(usage: &Usage, now: SystemTime) -> Option<Duration> {
    usage
        .resets_at
        .map(|at| at.duration_since(now).unwrap_or_default())
}

fn percent(share: f32) -> String {
    format!("{}%", (share * 100.0).round().max(0.0) as u32)
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// A length of time as people say it, such as "2 h 15 min" or "3 days 4 h".
fn span(length: Duration) -> String {
    let minutes = length.as_secs() / 60;
    let (days, hours, minutes) = (minutes / 1_440, minutes / 60 % 24, minutes % 60);
    match (days, hours, minutes) {
        (0, 0, 0) => "under a minute".to_owned(),
        (0, 0, minutes) => format!("{minutes} min"),
        (0, hours, 0) => format!("{hours} h"),
        (0, hours, minutes) => format!("{hours} h {minutes} min"),
        (1, hours, _) => format!("1 day {hours} h"),
        (days, hours, _) => format!("{days} days {hours} h"),
    }
}

fn ago(age: Duration) -> String {
    if age < Duration::from_secs(60) {
        "just now".to_owned()
    } else {
        format!("{} ago", span(age))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(
        state: UsageState,
        used: Option<f32>,
        resets_in: Option<u64>,
        now: SystemTime,
    ) -> Usage {
        Usage {
            limit: "5-hour limit".into(),
            used,
            resets_at: resets_in.map(|seconds| now + Duration::from_secs(seconds)),
            state,
        }
    }

    #[test]
    fn warnings_come_only_near_or_at_the_limit() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000);
        assert!(warning(
            "Claude",
            &usage(UsageState::Fine, Some(0.5), None, now),
            now
        )
        .is_none());
        assert_eq!(
            warning(
                "Claude",
                &usage(UsageState::Near, Some(0.854), Some(4_500), now),
                now
            ),
            Some("You've used 85% of your Claude 5-hour limit. It resets in 1 h 15 min.".into())
        );
        assert_eq!(
            warning("Claude", &usage(UsageState::Reached, None, None, now), now),
            Some("You've reached your Claude 5-hour limit.".into())
        );
    }

    #[test]
    fn settings_say_what_was_reported_or_that_nothing_was() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000);
        assert_eq!(summary(false, None, now), "Not reported by this program.");
        assert_eq!(
            summary(true, None, now),
            "Shows after your next request with it."
        );
        let reported = Reported {
            usage: usage(UsageState::Fine, Some(0.42), Some(7_200), now),
            at: now - Duration::from_secs(600),
        };
        assert_eq!(
            summary(true, Some(&reported), now),
            "5-hour limit: 42% used, resets in 2 h (as of 10 min ago)."
        );
    }

    #[test]
    fn spans_read_naturally() {
        assert_eq!(span(Duration::from_secs(30)), "under a minute");
        assert_eq!(span(Duration::from_secs(45 * 60)), "45 min");
        assert_eq!(span(Duration::from_secs(26 * 3_600)), "1 day 2 h");
        assert_eq!(
            span(Duration::from_secs(3 * 86_400 + 4 * 3_600)),
            "3 days 4 h"
        );
    }
}
