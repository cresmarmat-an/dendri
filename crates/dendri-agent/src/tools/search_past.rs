// Looks up what the user asked before and what Dendri did for it.
use chrono::NaiveDate;
use dendri_core::i18n::t;
use dendri_core::tr;
use serde_json::{json, Value};

use crate::past::Question;
use crate::tool::{ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

const NAME: &str = "search_past";
/// How the model writes a day.
const DAY: &str = "%Y-%m-%d";

pub fn register() -> ToolSpec {
    ToolSpec {
        name: NAME,
        description: "Look up earlier tasks: what the user asked, what you did for it and what you \
            answered, with the day and time, and your notes about them. Use it when they ask about \
            something from before that is not in this conversation, such as \"what was that file last month?\"",
        kind: ToolKind::Observe,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "about": { "type": "string", "description": "A few words likely to be in it: names, apps, files or topics. Leave it out to see what was done on certain days." },
                    "from": { "type": "string", "description": "The first day to look at, as YYYY-MM-DD." },
                    "to": { "type": "string", "description": "The last day to look at, as YYYY-MM-DD." }
                }
            })
        },
        summarize: |args| match args.get("about").and_then(Value::as_str).map(str::trim) {
            None | Some("") => t("Look through earlier tasks").to_owned(),
            Some(about) => tr!("Look for \"{}\" in earlier tasks", about),
        },
        mark: None,
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let question = question(args)?;
    context
        .past
        .look_up(&question)
        .map(ToolOutput::text)
        .map_err(|error| AgentError::Io(std::io::Error::other(error)))
}

fn question(args: &Value) -> Result<Question, AgentError> {
    let about = args
        .get("about")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Ok(Question {
        about: about.to_owned(),
        from: day(args, "from")?,
        to: day(args, "to")?,
    })
}

/// The day under `key`, when there is one.
fn day(args: &Value, key: &str) -> Result<Option<NaiveDate>, AgentError> {
    let Some(text) = args.get(key).and_then(Value::as_str).map(str::trim) else {
        return Ok(None);
    };
    if text.is_empty() {
        return Ok(None);
    }
    NaiveDate::parse_from_str(text, DAY)
        .map(Some)
        .map_err(|_| AgentError::BadArguments {
            tool: NAME.to_owned(),
            detail: format!("`{key}` must be a day such as 2026-11-03"),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_may_have_words_days_or_both() {
        assert_eq!(question(&json!({})).expect("fine"), Question::default());
        let both = question(&json!({ "about": "tax", "from": "2026-11-03", "to": "" }));
        let both = both.expect("fine");
        assert_eq!(both.about, "tax");
        assert_eq!(both.from, NaiveDate::from_ymd_opt(2026, 11, 3));
        assert_eq!(both.to, None);
        assert!(question(&json!({ "from": "last month" })).is_err());
    }
}
