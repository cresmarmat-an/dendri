/*!
    Usage limits in words: the lines Settings, Models shows for each provider
    and each of its limits, and the warning Dendri gives when a limit is close
    or reached. Only what a provider reported is said; nothing is estimated.
*/

use dendri_core::{i18n::t, tr};
use std::time::{Duration, SystemTime};

use dendri_agent::{Usage, UsageReading, UsageSource, UsageState};

/// What a provider last said about its limits, or why it could not be asked, and when.
#[derive(Debug, Clone, PartialEq)]
pub struct Reported {
    pub reading: Result<UsageReading, String>,
    pub at: SystemTime,
}

/** The line under a provider's name: its plan and how fresh the numbers are,
or why there are none. `checking` is true while it is being asked. */
pub fn status_line(
    source: UsageSource,
    reported: Option<&Reported>,
    checking: bool,
    now: SystemTime,
) -> String {
    let Some(reported) = reported else {
        return match source {
            UsageSource::None => t("Not reported by this program.").to_owned(),
            UsageSource::Replies => t("Shows after your next request with it.").to_owned(),
            UsageSource::Asked if checking => t("Checking\u{2026}").to_owned(),
            UsageSource::Asked => t("Not checked yet.").to_owned(),
        };
    };
    let fresh = if checking {
        t("checking again").to_owned()
    } else {
        tr!(
            "as of {}",
            ago(now.duration_since(reported.at).unwrap_or_default())
        )
    };
    match &reported.reading {
        Err(problem) => tr!("Could not check ({}): {}", fresh, problem),
        Ok(UsageReading::NoLimits(why)) => why.clone(),
        Ok(UsageReading::Limits { plan, limits, note }) => {
            let mut line = match plan {
                Some(plan) => format!("{plan}, {fresh}."),
                None => format!("{}.", capitalized(&fresh)),
            };
            if limits.is_empty() {
                line.push(' ');
                line.push_str(t("No limits reported."));
            }
            if let Some(note) = note {
                line.push(' ');
                line.push_str(note);
            }
            line
        }
    }
}

/// How much of a limit is used, such as "42%", or that the provider did not say.
pub fn used_text(usage: &Usage) -> String {
    match (usage.used, usage.state) {
        (Some(used), _) => percent(used),
        (None, UsageState::Reached) => t("Reached").to_owned(),
        (None, UsageState::Near) => t("Almost reached").to_owned(),
        (None, UsageState::Fine) => t("Not reported").to_owned(),
    }
}

/// When a limit resets, such as "Resets in 2 h 15 min", or nothing when the provider did not say.
pub fn reset_text(usage: &Usage, now: SystemTime) -> String {
    reset_left(usage, now).map_or_else(String::new, |left| {
        if left.is_zero() {
            t("Resetting now").to_owned()
        } else {
            tr!("Resets in {}", span(left))
        }
    })
}

/** The warning for a limit that is close or reached, naming the provider, or
nothing while the limit is not close. */
pub fn warning(provider: &str, usage: &Usage, now: SystemTime) -> Option<String> {
    let mut line = match (usage.state, usage.used) {
        (UsageState::Fine, _) => return None,
        (UsageState::Reached, _) => tr!("You've reached your {} {}.", provider, usage.limit),
        (UsageState::Near, Some(used)) => tr!(
            "You've used {} of your {} {}.",
            percent(used),
            provider,
            usage.limit
        ),
        (UsageState::Near, None) => tr!("You're close to your {} {}.", provider, usage.limit),
    };
    if let Some(left) = reset_left(usage, now).filter(|left| !left.is_zero()) {
        line.push(' ');
        line.push_str(&tr!("It resets in {}.", span(left)));
    }
    Some(line)
}

fn reset_left(usage: &Usage, now: SystemTime) -> Option<Duration> {
    usage
        .resets_at
        .map(|at| at.duration_since(now).unwrap_or_default())
}

/// A share as a whole percent; a little use that rounds to none reads "<1%".
fn percent(share: f32) -> String {
    let whole = (share * 100.0).round().max(0.0) as u32;
    if whole == 0 && share > 0.0 {
        "<1%".to_owned()
    } else {
        format!("{whole}%")
    }
}

/// Text with its first letter in capitals, for a limit's name at the start of a line.
pub fn capitalized(text: &str) -> String {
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
        (0, 0, 0) => t("under a minute").to_owned(),
        (0, 0, minutes) => tr!("{} min", minutes),
        (0, hours, 0) => tr!("{} h", hours),
        (0, hours, minutes) => tr!("{} h {} min", hours, minutes),
        (1, hours, _) => tr!("1 day {} h", hours),
        (days, hours, _) => tr!("{} days {} h", days, hours),
    }
}

fn ago(age: Duration) -> String {
    if age < Duration::from_secs(60) {
        t("just now").to_owned()
    } else {
        tr!("{} ago", span(age))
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
    fn status_lines_say_where_the_numbers_stand() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000);
        assert_eq!(
            status_line(UsageSource::None, None, false, now),
            "Not reported by this program."
        );
        assert_eq!(
            status_line(UsageSource::Replies, None, false, now),
            "Shows after your next request with it."
        );
        assert_eq!(
            status_line(UsageSource::Asked, None, true, now),
            "Checking\u{2026}"
        );
        let limits = Reported {
            reading: Ok(UsageReading::Limits {
                plan: Some("Max plan".into()),
                limits: vec![usage(UsageState::Fine, Some(0.42), Some(7_200), now)],
                note: None,
            }),
            at: now - Duration::from_secs(600),
        };
        assert_eq!(
            status_line(UsageSource::Asked, Some(&limits), false, now),
            "Max plan, as of 10 min ago."
        );
        assert_eq!(
            status_line(UsageSource::Asked, Some(&limits), true, now),
            "Max plan, checking again."
        );
        let none = Reported {
            reading: Ok(UsageReading::NoLimits(
                "Sign in to Codex to see its limits.".into(),
            )),
            at: now,
        };
        assert_eq!(
            status_line(UsageSource::Asked, Some(&none), false, now),
            "Sign in to Codex to see its limits."
        );
        let failed = Reported {
            reading: Err("timed out".into()),
            at: now,
        };
        assert_eq!(
            status_line(UsageSource::Asked, Some(&failed), false, now),
            "Could not check (as of just now): timed out"
        );
    }

    #[test]
    fn limit_lines_give_the_share_and_reset() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000);
        let used = usage(UsageState::Fine, Some(0.416), Some(8_100), now);
        assert_eq!(used_text(&used), "42%");
        assert_eq!(reset_text(&used, now), "Resets in 2 h 15 min");
        let tiny = usage(UsageState::Fine, Some(0.002), None, now);
        assert_eq!(used_text(&tiny), "<1%");
        assert_eq!(reset_text(&tiny, now), "");
        assert_eq!(
            used_text(&usage(UsageState::Reached, None, None, now)),
            "Reached"
        );
        assert_eq!(
            reset_text(&usage(UsageState::Fine, None, Some(0), now), now),
            "Resetting now"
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
