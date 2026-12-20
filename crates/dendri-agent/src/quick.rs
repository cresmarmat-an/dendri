/*!
    Requests Dendri carries out itself, at once, without asking a model. A
    model takes seconds for every step, which is worth it for a task but not
    for "open Spotify". Only plain, whole requests count: one that names an
    app the Start menu lists. Anything more, such as "open Spotify and play
    my liked songs" or a website, goes to the model as before.

    The action still goes through the executor, so it asks first when the
    control mode says so, waits while the user is still talking and shows in
    the bubbles like any other step.
*/

use serde_json::json;

use crate::executor::Executor;
use crate::tool::INTENT;
use crate::AgentError;

/// Something Dendri can do without a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Quick {
    /// Open the app with this name, as the user said it.
    OpenApp(String),
}

/// Words that open an app, in English and Filipino, longest first so "open up" wins over "open".
const OPEN_WORDS: &[&str] = &[
    "pakibuksan mo ang",
    "pakibuksan ang",
    "buksan mo ang",
    "buksan mo",
    "buksan ang",
    "pakibuksan",
    "open up",
    "buksan",
    "i-open",
    "launch",
    "start",
    "open",
];
/// Polite words around a request that change nothing.
const POLITE: &[&str] = &[
    "please",
    "pls",
    "can you",
    "could you",
    "would you",
    "will you",
    "hey dendri",
    "dendri",
    "for me",
    "po",
    "naman",
    "nga",
];
/** Words that make a request more than opening one app: a second step, a
place inside an app, a file or a website. These go to the model. */
const MORE_THAN_AN_APP: &[&str] = &[
    "and", "then", "after", "tapos", "at", "in", "on", "to", "with", "from", "into", "sa", "ng",
    "file", "files", "folder", "tab", "window", "document", "page", "website", "site", "link",
    "url", "new", "a", "an", "my", "this", "that", "it", "email", "message",
];
/// The longest app name, in words, taken as a plain request.
const MAX_NAME_WORDS: usize = 4;

/// The quick action a request asks for, or none when it needs a model.
pub fn parse(request: &str) -> Option<Quick> {
    let mut text = request
        .trim()
        .trim_end_matches(['.', '!', '?', ','])
        .to_lowercase();
    strip_polite(&mut text);
    let rest = OPEN_WORDS.iter().find_map(|word| {
        text.strip_prefix(word)
            .filter(|rest| rest.starts_with(' '))
            .map(str::trim)
    })?;
    let mut name = rest.to_owned();
    strip_polite(&mut name);
    let name = name
        .strip_prefix("the ")
        .unwrap_or(&name)
        .trim_end_matches(" app")
        .trim();
    let words: Vec<&str> = name.split_whitespace().collect();
    let plain = !words.is_empty()
        && words.len() <= MAX_NAME_WORDS
        && !words.iter().any(|word| MORE_THAN_AN_APP.contains(word))
        && !name.contains(['/', '\\', ':', ',', '@'])
        && !name.contains(".com");
    plain.then(|| Quick::OpenApp(words.join(" ")))
}

/// Takes polite words off both ends, as often as they appear.
fn strip_polite(text: &mut String) {
    loop {
        let trimmed = text.trim().trim_matches(',').trim();
        let shorter = POLITE.iter().find_map(|word| {
            trimmed
                .strip_prefix(word)
                .filter(|rest| rest.is_empty() || rest.starts_with([' ', ',']))
                .or_else(|| {
                    trimmed
                        .strip_suffix(word)
                        .filter(|rest| rest.is_empty() || rest.ends_with([' ', ',']))
                })
        });
        match shorter {
            Some(rest) => *text = rest.trim().trim_matches(',').trim().to_owned(),
            None => {
                *text = trimmed.to_owned();
                return;
            }
        }
    }
}

/** Carries out a quick action and returns what to tell the user. Returns
nothing when it turns out to need a model after all, such as an app the
Start menu does not list, so the request goes to the model instead. */
pub async fn carry_out(executor: &Executor, action: &Quick) -> Option<Result<String, AgentError>> {
    match action {
        Quick::OpenApp(name) => open_app(executor, name).await,
    }
}

async fn open_app(executor: &Executor, name: &str) -> Option<Result<String, AgentError>> {
    let wanted = name.to_owned();
    let found = tokio::task::spawn_blocking(move || dendri_desktop::apps::find(&wanted)).await;
    let app = match found {
        Ok(Ok(Some(app))) => app,
        Ok(Ok(None)) => return None,
        Ok(Err(error)) => {
            tracing::warn!(%error, "could not list installed apps; asking the model");
            return None;
        }
        Err(error) => {
            tracing::warn!(%error, "the app lookup stopped; asking the model");
            return None;
        }
    };
    let args = json!({ "name": app.name, INTENT: format!("Opening {}", app.name) });
    Some(
        executor
            .call("open_app", args)
            .await
            .map(|_| format!("Opening {}.", app.name)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(name: &str) -> Option<Quick> {
        Some(Quick::OpenApp(name.to_owned()))
    }

    #[test]
    fn plain_requests_to_open_an_app_are_quick() {
        assert_eq!(parse("Open Notepad"), open("notepad"));
        assert_eq!(parse("open spotify."), open("spotify"));
        assert_eq!(parse("Please launch Google Chrome"), open("google chrome"));
        assert_eq!(
            parse("Dendri, open the calculator app please"),
            open("calculator")
        );
        assert_eq!(
            parse("can you open up Visual Studio Code"),
            open("visual studio code")
        );
        assert_eq!(parse("buksan mo ang spotify"), open("spotify"));
        assert_eq!(parse("pakibuksan ang notepad po"), open("notepad"));
        assert_eq!(parse("start word"), open("word"));
    }

    #[test]
    fn anything_more_goes_to_the_model() {
        assert_eq!(parse("open spotify and play my liked songs"), None);
        assert_eq!(parse("open my downloads folder"), None);
        assert_eq!(parse("open a new tab in chrome"), None);
        assert_eq!(parse("open youtube.com"), None);
        assert_eq!(parse("open C:\\work\\notes.txt"), None);
        assert_eq!(parse("open"), None);
        assert_eq!(parse("opening hours of the bank"), None);
        assert_eq!(parse("write a letter to my landlord"), None);
        assert_eq!(parse("open the first file on the desktop"), None);
        assert_eq!(parse("start a timer for ten minutes please"), None);
    }
}
