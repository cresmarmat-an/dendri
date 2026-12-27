/*!
    Requests Dendri carries out itself, at once, without asking a model. A
    model takes seconds for every step, which is worth it for a task but not
    for "open Spotify" or "volume up". Only plain, whole requests count:
    opening an app the Start menu lists, changing the volume or brightness,
    minimizing, maximizing or snapping the window in use, switching to an
    open app, and a reminder with a plain time. Anything more, such as "open Spotify and play my liked songs"
    or a website, goes to the model as before.

    The action still goes through the executor, so it asks first when the
    control mode says so, waits while the user is still talking and shows in
    the bubbles like any other step.
*/

use chrono::{Local, NaiveDateTime};
use dendri_core::tr;
use serde_json::json;

use crate::executor::Executor;
use crate::plans::said::{self, Said};
use crate::plans::{timing, Repeat};
use crate::tool::INTENT;
use crate::AgentError;

/// Something Dendri can do without a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Quick {
    /// Open the app with this name, as the user said it.
    OpenApp(String),
    /// One action of the `system` tool, with its percent or app when it takes one.
    System {
        action: &'static str,
        percent: Option<u8>,
        app: Option<String>,
    },
    /// Take everything Dendri drew off the screen.
    EraseDrawings,
    /// Set a reminder.
    Remind(Said),
}

/// Whole requests that clear Dendri's drawings, in English and Filipino.
const ERASE_PHRASES: &[&str] = &[
    "clear the drawings",
    "clear the drawing",
    "clear drawings",
    "clear your drawings",
    "clear all drawings",
    "clear all the drawings",
    "erase the drawings",
    "erase the drawing",
    "erase drawings",
    "erase your drawings",
    "erase your drawing",
    "erase all drawings",
    "erase all the drawings",
    "remove the drawings",
    "remove the drawing",
    "remove your drawings",
    "remove all the drawings",
    "burahin ang drawing",
    "burahin ang mga drawing",
    "burahin mo ang drawing",
    "burahin mo ang mga drawing",
];

/** Whole requests that change the computer, in English and Filipino, and the
`system` action each one is. */
const SYSTEM_PHRASES: &[(&str, &str)] = &[
    ("volume up", "volume_up"),
    ("turn the volume up", "volume_up"),
    ("turn up the volume", "volume_up"),
    ("turn it up", "volume_up"),
    ("louder", "volume_up"),
    ("lakasan", "volume_up"),
    ("lakasan ang volume", "volume_up"),
    ("lakasan mo ang volume", "volume_up"),
    ("volume down", "volume_down"),
    ("turn the volume down", "volume_down"),
    ("turn down the volume", "volume_down"),
    ("turn it down", "volume_down"),
    ("quieter", "volume_down"),
    ("softer", "volume_down"),
    ("hinaan", "volume_down"),
    ("hinaan ang volume", "volume_down"),
    ("hinaan mo ang volume", "volume_down"),
    ("mute", "mute"),
    ("mute the sound", "mute"),
    ("mute the volume", "mute"),
    ("unmute", "unmute"),
    ("unmute the sound", "unmute"),
    ("brightness up", "brightness_up"),
    ("turn the brightness up", "brightness_up"),
    ("turn up the brightness", "brightness_up"),
    ("brighter", "brightness_up"),
    ("brightness down", "brightness_down"),
    ("turn the brightness down", "brightness_down"),
    ("turn down the brightness", "brightness_down"),
    ("dimmer", "brightness_down"),
    ("minimize", "minimize"),
    ("minimize this", "minimize"),
    ("minimize the window", "minimize"),
    ("minimize this window", "minimize"),
    ("maximize", "maximize"),
    ("maximize this", "maximize"),
    ("maximize the window", "maximize"),
    ("maximize this window", "maximize"),
    ("restore the window", "restore"),
    ("snap left", "snap_left"),
    ("snap it left", "snap_left"),
    ("snap this left", "snap_left"),
    ("snap the window left", "snap_left"),
    ("snap to the left", "snap_left"),
    ("snap right", "snap_right"),
    ("snap it right", "snap_right"),
    ("snap this right", "snap_right"),
    ("snap the window right", "snap_right"),
    ("snap to the right", "snap_right"),
];
/// Openings that set a level to a number, and the `system` action they are.
const SET_LEVEL: &[(&str, &str)] = &[
    ("set the volume to", "set_volume"),
    ("set volume to", "set_volume"),
    ("volume to", "set_volume"),
    ("volume", "set_volume"),
    ("set the brightness to", "set_brightness"),
    ("set brightness to", "set_brightness"),
    ("brightness to", "set_brightness"),
    ("brightness", "set_brightness"),
];
/// Openings that switch to an open app.
const SWITCH_WORDS: &[&str] = &["switch to", "go back to", "lipat sa", "lumipat sa"];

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

/// The quick action a request asks for at the time `now`, or none when it needs a model.
pub fn parse(request: &str, now: NaiveDateTime) -> Option<Quick> {
    if let Some(said) = said::reminder(request, now) {
        return Some(Quick::Remind(said));
    }
    let mut text = request
        .trim()
        .trim_end_matches(['.', '!', '?', ','])
        .to_lowercase();
    strip_polite(&mut text);
    if ERASE_PHRASES.contains(&text.as_str()) {
        return Some(Quick::EraseDrawings);
    }
    if let Some(quick) = parse_system(&text) {
        return Some(quick);
    }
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

/// A whole request to change the computer, already lowercased and stripped of polite words.
fn parse_system(text: &str) -> Option<Quick> {
    let system = |action: &'static str, percent: Option<u8>, app: Option<String>| Quick::System {
        action,
        percent,
        app,
    };
    if let Some((_, action)) = SYSTEM_PHRASES.iter().find(|(phrase, _)| *phrase == text) {
        return Some(system(action, None, None));
    }
    for (opening, action) in SET_LEVEL {
        let Some(rest) = text
            .strip_prefix(opening)
            .filter(|rest| rest.starts_with(' '))
        else {
            continue;
        };
        let number = rest
            .trim()
            .trim_end_matches('%')
            .trim()
            .trim_end_matches(" percent");
        if let Ok(level) = number.trim().parse::<u8>() {
            return (level <= 100).then(|| system(action, Some(level), None));
        }
    }
    let app = SWITCH_WORDS.iter().find_map(|word| {
        text.strip_prefix(word)
            .filter(|rest| rest.starts_with(' '))
            .map(str::trim)
    })?;
    let app = app
        .strip_prefix("the ")
        .unwrap_or(app)
        .trim_end_matches(" app")
        .trim();
    let words = app.split_whitespace().count();
    (words > 0 && words <= MAX_NAME_WORDS && !app.contains(['/', '\\', ':', ',']))
        .then(|| system("switch_to", None, Some(app.to_owned())))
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
        Quick::System {
            action,
            percent,
            app,
        } => Some(change_system(executor, action, *percent, app.as_deref()).await),
        Quick::Remind(said) => Some(remind(executor, said).await),
        Quick::EraseDrawings => Some(
            executor
                .call("erase_drawing", json!({}))
                .await
                .map(|output| output.text),
        ),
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

/// Sets a reminder through the tool, so it shows as a step like any other.
async fn remind(executor: &Executor, said: &Said) -> Result<String, AgentError> {
    let mut args = json!({
        "text": said.text,
        "at": said.timing.first.format(timing::AT_FORMAT).to_string(),
    });
    if let Repeat::Days(days) = &said.timing.repeat {
        let days: Vec<String> = days.iter().map(ToString::to_string).collect();
        args["repeat"] = json!(days);
    }
    executor.call("set_reminder", args).await?;
    Ok(tr!(
        "I'll remind you: {}. {}.",
        said.text,
        timing::in_words(&said.timing, Local::now().date_naive())
    ))
}

/// Changes the computer through the `system` tool and says what changed.
async fn change_system(
    executor: &Executor,
    action: &str,
    percent: Option<u8>,
    app: Option<&str>,
) -> Result<String, AgentError> {
    let mut args = json!({ "action": action, INTENT: "Changing it right away" });
    if let Some(percent) = percent {
        args["percent"] = json!(percent);
    }
    if let Some(app) = app {
        args["app"] = json!(app);
    }
    executor
        .call("system", args)
        .await
        .map(|output| output.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the time, for requests that name none.
    fn parse(request: &str) -> Option<Quick> {
        super::parse(request, NaiveDateTime::default())
    }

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

    fn system(action: &'static str, percent: Option<u8>, app: Option<&str>) -> Option<Quick> {
        Some(Quick::System {
            action,
            percent,
            app: app.map(str::to_owned),
        })
    }

    #[test]
    fn plain_requests_to_change_the_computer_are_quick() {
        assert_eq!(parse("Volume up"), system("volume_up", None, None));
        assert_eq!(
            parse("please turn the volume down."),
            system("volume_down", None, None)
        );
        assert_eq!(
            parse("lakasan mo ang volume"),
            system("volume_up", None, None)
        );
        assert_eq!(parse("Mute"), system("mute", None, None));
        assert_eq!(
            parse("set the volume to 40%"),
            system("set_volume", Some(40), None)
        );
        assert_eq!(parse("volume 70"), system("set_volume", Some(70), None));
        assert_eq!(
            parse("brightness to 30 percent"),
            system("set_brightness", Some(30), None)
        );
        assert_eq!(
            parse("Dendri, minimize this window"),
            system("minimize", None, None)
        );
        assert_eq!(parse("snap it left"), system("snap_left", None, None));
        assert_eq!(
            parse("switch to Chrome"),
            system("switch_to", None, Some("chrome"))
        );
        assert_eq!(
            parse("lipat sa spotify po"),
            system("switch_to", None, Some("spotify"))
        );
    }

    #[test]
    fn clearing_the_drawings_is_quick() {
        assert_eq!(
            parse("Please clear the drawings."),
            Some(Quick::EraseDrawings)
        );
        assert_eq!(
            parse("burahin mo ang drawing po"),
            Some(Quick::EraseDrawings)
        );
        assert_eq!(parse("erase the red arrow"), None);
        assert_eq!(parse("erase the drawings folder"), None);
    }

    #[test]
    fn changes_with_more_to_them_go_to_the_model() {
        assert_eq!(parse("set the volume to 400"), None);
        assert_eq!(parse("volume up and open spotify"), None);
        assert_eq!(
            parse("switch to the second tab in chrome, then reload"),
            None
        );
        assert_eq!(
            parse("make the volume a bit louder for this song only"),
            None
        );
        assert_eq!(parse("mute my microphone in zoom"), None);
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
