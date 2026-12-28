/*!
    An API's refusal in plain words: what happened and what the user can do
    about it. Each kind of refusal is one `Kind`, told apart by the status and
    the codes services send, and one line of words in `advice`. The service's
    whole reply goes to the log, and its own message is shown under Dendri's
    words only where it adds something.
*/

use std::fmt;

use dendri_core::{i18n::t, tr};
use reqwest::header::{HeaderMap, RETRY_AFTER};
use serde_json::Value;

use crate::memory::looks_secret;

/// Longest message of a service shown to the user, in characters.
const LONGEST_SAID: usize = 300;
/// What stands before the number of tokens the credits still cover.
const AFFORDABLE: &str = "can only afford ";
/** The field that caps an answer's length, and that such a message asks for less
of. It goes only to a service that named it: without a cap a model answers as
long as it needs, and services differ in what they call it. */
pub const LIMIT_FIELD: &str = "max_tokens";

/// Why a service refused a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The account has too few credits left for the request.
    Credits,
    /// The credits are there but held for a moment by requests just sent.
    CreditsHeld,
    /// A spending limit the user or the service set is used up.
    SpendingLimit,
    /// Too many requests or tokens in a while.
    TooMuch,
    Key,
    NotAllowed,
    /// No such model, or nothing at that address.
    NotFound,
    TooLong,
    /// The service has trouble of its own.
    Down,
    Other,
}

/// Codes and types in a reply's `error` that say more than the status does.
const CODES: [(&str, Kind); 16] = [
    ("insufficient_quota", Kind::Credits),
    ("credit_balance_exhausted", Kind::Credits),
    ("billing_error", Kind::Credits),
    ("openrouter_credits", Kind::Credits),
    ("openrouter_in_flight_budget", Kind::CreditsHeld),
    ("openrouter_key_limit", Kind::SpendingLimit),
    ("organization_spend_limit_exceeded", Kind::SpendingLimit),
    ("project_spend_limit_exceeded", Kind::SpendingLimit),
    ("api_key_spend_limit_exceeded", Kind::SpendingLimit),
    ("organization_usage_limit_exceeded", Kind::SpendingLimit),
    ("invalid_api_key", Kind::Key),
    ("authentication_error", Kind::Key),
    ("model_not_found", Kind::NotFound),
    ("context_length_exceeded", Kind::TooLong),
    ("request_too_large", Kind::TooLong),
    ("overloaded_error", Kind::Down),
];

/// Words in a message that say more than the status, for services that send no code of their own.
const PHRASES: [(&str, Kind); 3] = [
    ("credit balance is too low", Kind::Credits),
    ("insufficient balance", Kind::Credits),
    ("api key not valid", Kind::Key),
];

/// A service's refusal of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The service as the user knows it, such as the name of their saved key.
    service: String,
    status: u16,
    kind: Kind,
    /// The service's own message, on one line, when it sent one.
    said: Option<String>,
    affordable: Option<u32>,
}

impl Refusal {
    /// Reads a refusal from the status, headers and body of a reply.
    pub fn read(service: &str, status: u16, headers: &HeaderMap, body: &str) -> Self {
        let reply = serde_json::from_str::<Value>(body).unwrap_or_default();
        let error = error_in(&reply);
        let said = error.and_then(message_in).or_else(|| plain_text(body));
        let mut kind = kind_of(status, error, said.as_deref());
        // Credits that come with a time to try again are only held by other requests.
        if kind == Kind::Credits && headers.contains_key(RETRY_AFTER) {
            kind = Kind::CreditsHeld;
        }
        Self {
            service: service.to_owned(),
            status,
            kind,
            affordable: said.as_deref().and_then(affordable_in),
            said,
        }
    }

    /** Reads the failure a service reported inside a reply that began as a
    success, or nothing when the reply holds none. */
    pub fn inside(service: &str, reply: &Value) -> Option<Self> {
        let error = error_in(reply).or_else(|| {
            reply
                .pointer("/choices/0/error")
                .filter(|error| !error.is_null())
        })?;
        let status = error
            .get("code")
            .and_then(Value::as_u64)
            .and_then(|code| u16::try_from(code).ok())
            .unwrap_or(500);
        let said = message_in(error);
        Some(Self {
            service: service.to_owned(),
            status,
            kind: kind_of(status, Some(error), said.as_deref()),
            affordable: None,
            said,
        })
    }

    /** How many tokens the credits cover, when the service refused only
    because the request could have taken more than that. */
    pub fn affordable(&self) -> Option<u32> {
        self.affordable.filter(|_| self.kind == Kind::Credits)
    }

    /// What happened and what to do about it.
    fn advice(&self) -> String {
        let service = &self.service;
        match self.kind {
            Kind::Credits => tr!("Your {} credits do not cover this request. Add credits there, or choose a cheaper model in Settings > Models.", service),
            Kind::CreditsHeld => tr!("{} is still counting your last requests against your credits. Try again in a moment.", service),
            Kind::SpendingLimit => tr!("You've reached a spending limit at {}. Raise it there, wait until it resets, or choose another model in Settings > Models.", service),
            Kind::TooMuch => tr!("You've reached a usage limit at {}. Wait a little and try again, or choose another model in Settings > Models.", service),
            Kind::Key => tr!("{} did not accept your key. Check it in Settings > Providers.", service),
            Kind::NotAllowed => tr!("{} did not allow this request.", service),
            Kind::NotFound => tr!("{} does not have this model. Choose another in Settings > Models, or check the address in Settings > Providers.", service),
            Kind::TooLong => t("This is too long for the model. Use Start fresh in Settings > General, or choose another model in Settings > Models.").to_owned(),
            Kind::Down => tr!("{} is having trouble right now. Try again in a moment, or choose another model in Settings > Models.", service),
            Kind::Other => tr!("{} could not do this (error {}).", service, self.status),
        }
    }

    /// The service's own message, where it tells the user more than the advice does.
    fn adds(&self) -> Option<&str> {
        let tells = !matches!(self.kind, Kind::Credits | Kind::CreditsHeld | Kind::Key);
        self.said
            .as_deref()
            .filter(|said| tells && !looks_secret(said))
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.advice())?;
        if let Some(said) = self.adds() {
            let quoted = tr!("{} says: \"{}\"", self.service, shortened(said));
            write!(formatter, "\n{quoted}")?;
        }
        Ok(())
    }
}

/// The `error` of a reply, which some services wrap in a list.
fn error_in(reply: &Value) -> Option<&Value> {
    reply
        .get("error")
        .or_else(|| reply.get(0)?.get("error"))
        .filter(|error| !error.is_null())
}

fn message_in(error: &Value) -> Option<String> {
    let message = error.get("message").unwrap_or(error).as_str()?;
    on_one_line(message)
}

/// A body that is a sentence rather than data or a web page.
fn plain_text(body: &str) -> Option<String> {
    let body = body.trim();
    if body.starts_with(['<', '{', '[']) {
        return None;
    }
    on_one_line(body)
}

fn on_one_line(text: &str) -> Option<String> {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty()).then_some(line)
}

fn shortened(text: &str) -> String {
    if text.chars().count() <= LONGEST_SAID {
        return text.to_owned();
    }
    let kept: String = text.chars().take(LONGEST_SAID).collect();
    format!("{}\u{2026}", kept.trim_end())
}

fn kind_of(status: u16, error: Option<&Value>, said: Option<&str>) -> Kind {
    let coded = error.and_then(|error| {
        ["/metadata/limit_source", "/code", "/type"]
            .into_iter()
            .filter_map(|place| error.pointer(place)?.as_str())
            .find_map(|code| known(&CODES, |name| name == code))
    });
    let phrased = || {
        let said = said?.to_lowercase();
        known(&PHRASES, |phrase| said.contains(phrase))
    };
    coded.or_else(phrased).unwrap_or(match status {
        401 => Kind::Key,
        402 => Kind::Credits,
        403 => Kind::NotAllowed,
        404 => Kind::NotFound,
        413 => Kind::TooLong,
        429 => Kind::TooMuch,
        408 | 500.. => Kind::Down,
        _ => Kind::Other,
    })
}

fn known(list: &[(&str, Kind)], matches: impl Fn(&str) -> bool) -> Option<Kind> {
    list.iter()
        .find(|(name, _)| matches(name))
        .map(|(_, kind)| *kind)
}

/** The number in "You requested up to 65536 tokens, but can only afford 9411",
in a message that names the field to lower. */
fn affordable_in(said: &str) -> Option<u32> {
    if !said.contains(LIMIT_FIELD) {
        return None;
    }
    let (_, after) = said.split_once(AFFORDABLE)?;
    let digits: String = after
        .chars()
        .take_while(|character| character.is_ascii_digit() || *character == ',')
        .filter(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dendri_core::i18n;

    /// What OpenRouter answered on a user's computer.
    const NO_CREDITS: &str = r#"{"error":{"message":"This request requires more credits, or fewer max_tokens. You requested up to 65536 tokens, but can only afford 9411. To increase, visit https://openrouter.ai/settings/credits and add more credits","code":402}}"#;

    fn read(status: u16, body: &str) -> Refusal {
        Refusal::read("OpenRouter", status, &HeaderMap::new(), body)
    }

    #[test]
    fn too_few_credits_read_as_a_sentence_and_not_as_data() {
        let refusal = read(402, NO_CREDITS);
        assert_eq!(
            refusal.to_string(),
            "Your OpenRouter credits do not cover this request. Add credits there, or choose a cheaper model in Settings > Models."
        );
        assert_eq!(refusal.affordable(), Some(9411));
    }

    #[test]
    fn only_a_refusal_over_max_tokens_says_what_the_credits_cover() {
        let message = |text: &str| format!(r#"{{"error":{{"message":"{text}"}}}}"#);
        let cases = [
            (
                402,
                "Fewer max_tokens, you can only afford 9,411.",
                Some(9411),
            ),
            (402, "Fewer max_tokens, you can only afford 0.", Some(0)),
            (402, "You can only afford 9411 of these.", None),
            (402, "Fewer max_tokens, you can only afford little.", None),
            (
                402,
                "Fewer max_tokens, you can only afford 99999999999.",
                None,
            ),
            (429, "Fewer max_tokens, you can only afford 9411.", None),
            (402, "Insufficient credits", None),
        ];
        for (status, text, covered) in cases {
            assert_eq!(read(status, &message(text)).affordable(), covered, "{text}");
        }
    }

    #[test]
    fn a_code_says_more_than_the_status() {
        let cases = [
            (
                429,
                r#"{"error":{"message":"You exceeded your current quota","type":"insufficient_quota","code":"insufficient_quota"}}"#,
                Kind::Credits,
            ),
            (
                429,
                r#"{"error":{"message":"Slow down","type":"rate_limit_error","code":"slow_down"}}"#,
                Kind::TooMuch,
            ),
            (
                402,
                r#"{"error":{"message":"No","code":402,"metadata":{"limit_source":"openrouter_key_limit"}}}"#,
                Kind::SpendingLimit,
            ),
            (
                400,
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"Your credit balance is too low to access the API."}}"#,
                Kind::Credits,
            ),
            (
                400,
                r#"[{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}]"#,
                Kind::Key,
            ),
            (
                400,
                r#"{"error":{"message":"Too many tokens","code":"context_length_exceeded"}}"#,
                Kind::TooLong,
            ),
            (
                402,
                r#"{"error":{"message":"Insufficient Balance"}}"#,
                Kind::Credits,
            ),
            (401, "", Kind::Key),
            (404, "404 page not found", Kind::NotFound),
            (
                529,
                r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
                Kind::Down,
            ),
            (502, "<html><body>Bad gateway</body></html>", Kind::Down),
            (418, "{", Kind::Other),
        ];
        for (status, body, kind) in cases {
            assert_eq!(read(status, body).kind, kind, "{status} {body}");
        }
    }

    #[test]
    fn credits_with_a_time_to_try_again_are_only_held() {
        let mut headers = HeaderMap::new();
        headers.insert(RETRY_AFTER, reqwest::header::HeaderValue::from_static("3"));
        let refusal = Refusal::read("OpenRouter", 402, &headers, NO_CREDITS);
        assert_eq!(refusal.kind, Kind::CreditsHeld);
        assert_eq!(refusal.affordable(), None);
    }

    #[test]
    fn the_services_own_message_shows_where_it_helps_and_stays_short() {
        let said = "Rate limit reached for requests per day (RPD): limit 50. Try again in 28m.";
        let shown = read(429, &format!(r#"{{"error":{{"message":"{said}"}}}}"#)).to_string();
        assert!(shown.ends_with(&format!("\nOpenRouter says: \"{said}\"")));
        let long = "word ".repeat(400);
        let shown = read(400, &format!(r#"{{"error":{{"message":"{long}"}}}}"#)).to_string();
        assert!(shown.chars().count() < LONGEST_SAID + 80, "{shown}");
        // A web page and a message that may hold a key are never shown.
        for body in [
            "<html>Bad gateway</html>",
            r#"{"error":{"message":"Bad password hunter2"}}"#,
        ] {
            assert!(!read(400, body).to_string().contains("says"), "{body}");
        }
    }

    #[test]
    fn a_failure_inside_a_reply_is_found_and_an_answer_is_not() {
        let body =
            serde_json::json!({ "error": { "code": 502, "message": "Provider returned error" } });
        let refusal = Refusal::inside("OpenRouter", &body).expect("a failure");
        assert_eq!(refusal.kind, Kind::Down);
        let body = serde_json::json!({ "choices": [{ "finish_reason": "error", "error": { "message": "Gone" }, "message": { "content": "Half" } }] });
        assert!(Refusal::inside("OpenRouter", &body).is_some());
        let body =
            serde_json::json!({ "error": null, "choices": [{ "message": { "content": "Hi" } }] });
        assert_eq!(Refusal::inside("OpenRouter", &body), None);
    }

    #[test]
    fn every_refusal_is_translated() {
        for language in i18n::languages().iter().skip(1) {
            let missing = i18n::missing_in(language.code, || {
                for (_, kind) in CODES {
                    let mut refusal = read(400, r#"{"error":{"message":"Why"}}"#);
                    refusal.kind = kind;
                    let _ = refusal.to_string();
                }
                for status in [403, 418, 429] {
                    let _ = read(status, "Why").to_string();
                }
            });
            assert!(
                missing.is_empty(),
                "{} has no words for: {missing:#?}",
                language.code
            );
        }
    }
}
