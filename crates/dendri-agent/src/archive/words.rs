/*!
    Turns what someone typed into a search. Every word is quoted, so nothing in
    it is taken for the search language, and the last one also finds words that
    only start with it, because the user may still be typing.
*/

/// The words of `text`, each quoted for the search language.
fn quoted(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| format!("\"{word}\""))
}

/// Finds what holds every word of `text`; nothing when it has no words.
pub fn all_of(text: &str) -> Option<String> {
    let words: Vec<String> = quoted(text).collect();
    (!words.is_empty()).then(|| format!("{}*", words.join(" ")))
}

/// Finds what holds any of `words`, the best matches first when ordered by rank; nothing without words.
pub fn any_of<'a>(words: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let words: Vec<String> = words.into_iter().flat_map(quoted).collect();
    (!words.is_empty()).then(|| words.join(" OR "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_quoted_and_the_last_may_be_unfinished() {
        assert_eq!(
            all_of("tax form (2026) inv").as_deref(),
            Some("\"tax\" \"form\" \"2026\" \"inv\"*")
        );
        assert_eq!(all_of("\" * - ()"), None);
        assert_eq!(all_of(""), None);
    }

    #[test]
    fn nothing_typed_reaches_the_search_language() {
        assert_eq!(
            any_of(["NOT", "a:b", "x\"y"]).as_deref(),
            Some("\"NOT\" OR \"a\" OR \"b\" OR \"x\" OR \"y\"")
        );
        assert_eq!(any_of([]), None);
    }
}
