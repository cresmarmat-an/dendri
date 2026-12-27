/*!
    The words Dendri shows, in the language the user picked. English is
    written where it is used and is also the key for every other language, so
    text that is not translated yet still shows.

    A language is one file in `assets/languages`, named by its code: its own
    name and its translations. Adding one is adding a file.
*/

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use serde::Deserialize;

mod files {
    include!(concat!(env!("OUT_DIR"), "/languages.rs"));
}

/// The language the interface is written in.
pub const ENGLISH: &str = "en";

/// A language file.
#[derive(Deserialize)]
struct LanguageFile {
    name: String,
    strings: HashMap<String, String>,
}

/// One language to choose from.
pub struct Language {
    /// What the settings file calls it, such as "fil".
    pub code: &'static str,
    /// What it calls itself.
    pub name: String,
    strings: HashMap<String, String>,
}

/// Every language there is, English first.
pub fn languages() -> &'static [Language] {
    static LANGUAGES: OnceLock<Vec<Language>> = OnceLock::new();
    LANGUAGES.get_or_init(|| {
        let english = Language {
            code: ENGLISH,
            name: "English".to_owned(),
            strings: HashMap::new(),
        };
        let others = files::FILES.iter().filter_map(|(code, text)| {
            let file: LanguageFile = toml::from_str(text)
                .inspect_err(|error| tracing::error!(code, %error, "a language file is not valid"))
                .ok()?;
            Some(Language {
                code,
                name: file.name,
                strings: file.strings,
            })
        });
        std::iter::once(english).chain(others).collect()
    })
}

/// Index of the language in use.
static CURRENT: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    /// A language this thread uses for a moment instead.
    static INSTEAD: Cell<Option<usize>> = const { Cell::new(None) };
    /// Text asked for and not found, while something collects it.
    static MISSING: RefCell<Option<BTreeSet<String>>> = const { RefCell::new(None) };
}

/// Shows everything in the language called `code` from now on, or in English when there is none.
pub fn choose(code: &str) {
    CURRENT.store(index_of(code), Ordering::Relaxed);
}

fn index_of(code: &str) -> usize {
    languages()
        .iter()
        .position(|language| language.code == code)
        .unwrap_or(0)
}

/** Runs `make` with this thread's words in the language called `code`, such as
English for text that is read aloud or pasted into a report. */
pub fn in_language<R>(code: &str, make: impl FnOnce() -> R) -> R {
    /// Puts the language back even when `make` panics.
    struct Back(Option<usize>);
    impl Drop for Back {
        fn drop(&mut self) {
            INSTEAD.set(self.0);
        }
    }
    let _back = Back(INSTEAD.replace(Some(index_of(code))));
    make()
}

/// `english` in the language in use, or as it is when that language has no words for it.
pub fn t(english: &str) -> &str {
    let index = INSTEAD
        .get()
        .unwrap_or_else(|| CURRENT.load(Ordering::Relaxed));
    if index == 0 || english.is_empty() {
        return english;
    }
    let translated = languages()
        .get(index)
        .and_then(|language| language.strings.get(english));
    match translated {
        Some(translated) => translated,
        None => {
            MISSING.with_borrow_mut(|missing| {
                if let Some(missing) = missing {
                    missing.insert(english.to_owned());
                }
            });
            english
        }
    }
}

/** Runs `make` in the language called `code` and returns the text it asked
for that has no words there, for the tests that keep languages complete. */
pub fn missing_in(code: &str, make: impl FnOnce()) -> BTreeSet<String> {
    MISSING.set(Some(BTreeSet::new()));
    in_language(code, make);
    MISSING.take().unwrap_or_default()
}

/** Puts values into a translated template. `{}` takes the next value and `{0}`
a certain one, since another language may need them in another order. Use the
`tr!` macro instead of calling this. */
pub fn fill(template: &str, values: &[&dyn Display]) -> String {
    let mut filled = String::with_capacity(template.len() + values.len() * 8);
    let mut next = 0;
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        filled.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let slot = after
            .find('}')
            .map(|end| (&after[..end], &after[end + 1..]));
        let index = match slot {
            Some(("", _)) => {
                next += 1;
                Some(next - 1)
            }
            Some((number, _)) => number.parse().ok(),
            None => None,
        };
        match (index.and_then(|index: usize| values.get(index)), slot) {
            (Some(value), Some((_, after))) => {
                filled.push_str(&value.to_string());
                rest = after;
            }
            _ => {
                filled.push('{');
                rest = after;
            }
        }
    }
    filled.push_str(rest);
    filled
}

/** Translated text with values in it: `tr!("Say \"{}\" to wake it.", phrase)`.
Each `{}` in the English takes the next value. */
#[macro_export]
macro_rules! tr {
    ($english:literal $(, $value:expr)* $(,)?) => {
        $crate::i18n::fill($crate::i18n::t($english), &[$(&$value as &dyn ::std::fmt::Display),*])
    };
}

/** Words for a widget to show. A string literal is English to translate; a
`String` was put together or translated already, or is a name that has no
translation, and shows as it is. */
#[derive(Debug, Clone)]
pub enum Words<'a> {
    English(&'a str),
    Ready(Cow<'a, str>),
}

impl<'a> Words<'a> {
    /// What to show.
    pub fn shown(&self) -> &str {
        match self {
            Self::English(text) => t(text),
            Self::Ready(text) => text,
        }
    }

    /// The English they come from, so a search in English finds them too.
    pub fn english(&self) -> &str {
        match self {
            Self::English(text) => text,
            Self::Ready(text) => text,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.english().is_empty()
    }
}

impl<'a> From<&'a str> for Words<'a> {
    fn from(english: &'a str) -> Self {
        Self::English(english)
    }
}

impl From<String> for Words<'_> {
    fn from(ready: String) -> Self {
        Self::Ready(Cow::Owned(ready))
    }
}

impl<'a> From<&'a String> for Words<'a> {
    fn from(ready: &'a String) -> Self {
        Self::Ready(Cow::Borrowed(ready))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_file_is_valid_and_keeps_its_values() {
        assert_eq!(languages().len(), files::FILES.len() + 1);
        for language in languages() {
            assert!(!language.name.trim().is_empty());
            for (english, translated) in &language.strings {
                assert!(!translated.trim().is_empty(), "{english} has no words");
                let slots = |text: &str| text.matches('{').count();
                assert_eq!(
                    slots(english),
                    slots(translated),
                    "{} loses or adds a value in: {english}",
                    language.code
                );
                assert!(!translated.contains('\u{2014}'), "{english}");
            }
        }
    }

    #[test]
    fn values_go_in_by_order_or_by_number() {
        assert_eq!(fill("{} of {}", &[&1, &"two"]), "1 of two");
        assert_eq!(fill("{1} sa {0}", &[&1, &"two"]), "two sa 1");
        assert_eq!(fill("no values", &[]), "no values");
        assert_eq!(fill("{} and {}", &[&1]), "1 and {}");
        assert_eq!(fill("a { b", &[&1]), "a { b");
        assert_eq!(fill("{name}", &[&1]), "{name}");
        assert_eq!(tr!("{} left", 3), "3 left");
    }

    #[test]
    fn a_language_can_be_used_for_a_moment() {
        assert_eq!(
            in_language("fil", || t("Settings").to_owned()),
            "Mga setting"
        );
        assert_eq!(t("Settings"), "Settings");
        assert_eq!(in_language("xx", || t("Settings").to_owned()), "Settings");
    }

    #[test]
    fn english_stays_as_written_and_ready_words_are_left_alone() {
        assert_eq!(t("Never translated"), "Never translated");
        let words = Words::from("Settings".to_owned());
        assert_eq!((words.shown(), words.english()), ("Settings", "Settings"));
        assert!(Words::from("").is_empty());
    }
}
