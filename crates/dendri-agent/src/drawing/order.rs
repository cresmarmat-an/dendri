/*!
    Plain requests about what is drawn, carried out by Dendri itself at once.
    They never need a model, so the screen can always be cleared: with the
    usage limit reached, no internet, or a task still under way.
*/

use std::time::Instant;

use super::Board;
use crate::quick::plain;

/// What a request asks of the drawings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    /// Take everything off.
    Clear,
    /// Erase what went up last, all of it when several were drawn at once.
    EraseLast,
    /// Erase the one called this.
    Erase(String),
    /// Bring back what left last.
    BringBack,
}

/// Words that take something away, in English and Filipino, longest first.
const CLEAR_WORDS: &[&str] = &[
    "tanggalin mo",
    "burahin mo",
    "get rid of",
    "linisin mo",
    "take down",
    "tanggalin",
    "alisin mo",
    "take off",
    "clean up",
    "burahin",
    "linisin",
    "alisin",
    "remove",
    "delete",
    "clear",
    "erase",
    "clean",
    "wipe",
    "hide",
];
/// The ones said of drawings alone, so "erase the arrow" is safe to take as one.
const ERASE_WORDS: &[&str] = &["erase", "burahin mo", "burahin"];
/// Words in front of what is meant that change nothing.
const LEADS: &[&str] = &[
    "ang lahat ng",
    "lahat ng",
    "ang mga",
    "all of",
    "yung mga",
    "ang",
    "yung",
    "mga",
    "all",
    "the",
    "your",
    "my",
    "those",
    "these",
    "this",
    "that",
    "every",
    "any",
    "of",
];
/// Where the drawings are or whose they are, at the end of a request.
const TAILS: &[&str] = &[
    "on the screen",
    "on my screen",
    "on screen",
    "from the screen",
    "from my screen",
    "off the screen",
    "off my screen",
    "sa screen ko",
    "sa screen",
    "right now",
    "now",
    "mo",
];
/// Endings that say Dendri made it.
const MADE: &[&str] = &[
    "that you drew",
    "that you made",
    "you have drawn",
    "you've drawn",
    "you drew",
    "you made",
    "na ginuhit",
    "na iginuhit",
];
const DRAWINGS: &[&str] = &[
    "drawing",
    "drawings",
    "sketch",
    "sketches",
    "doodle",
    "doodles",
    "annotation",
    "annotations",
    "guhit",
];
const EVERYTHING: &[&str] = &[
    "everything",
    "all",
    "them",
    "lahat",
    "ang lahat",
    "all of it",
];
const SCREEN: &[&str] = &["screen", "the screen", "my screen", "ang screen"];
/// Words for what was drawn last, without its name.
const LAST: &[&str] = &["it", "that", "this", "ito", "iyan"];
const BRING_BACK: &[&str] = &[
    "bring back the drawing",
    "bring back the drawings",
    "bring the drawing back",
    "bring the drawings back",
    "bring back your drawings",
    "bring them back",
    "show the drawings again",
    "undo the erase",
    "undo erase",
    "ibalik ang drawing",
    "ibalik ang mga drawing",
    "ibalik mo ang drawing",
    "ibalik mo ang mga drawing",
];

/// What `request` asks of the drawings, or nothing when it is about something else.
pub fn parse(request: &str) -> Option<Order> {
    let text = plain(request);
    if BRING_BACK.contains(&text.as_str()) {
        return Some(Order::BringBack);
    }
    let (verb, rest) = CLEAR_WORDS
        .iter()
        .find_map(|verb| Some((*verb, text.strip_prefix(verb)?.strip_prefix(' ')?)))?;
    let rest = rest.trim();
    if SCREEN.contains(&rest) {
        return Some(Order::Clear);
    }
    let rest = without_tails(rest, TAILS);
    let made = without_tails(rest, MADE);
    let what = without_leads(made);
    if DRAWINGS.contains(&what) {
        return Some(Order::Clear);
    }
    if made != rest {
        // "What you drew", "everything you made".
        let everything = what.is_empty() || what == "what" || EVERYTHING.contains(&what);
        return everything.then_some(Order::Clear);
    }
    if !ERASE_WORDS.contains(&verb) {
        return None;
    }
    if EVERYTHING.contains(&rest) {
        return Some(Order::Clear);
    }
    if LAST.contains(&rest) {
        return Some(Order::EraseLast);
    }
    (!what.is_empty()).then(|| Order::Erase(what.to_owned()))
}

fn without_tails<'a>(text: &'a str, tails: &[&str]) -> &'a str {
    let mut text = text;
    while let Some(shorter) = tails.iter().find_map(|tail| {
        text.strip_suffix(tail)
            .filter(|rest| rest.is_empty() || rest.ends_with(' '))
    }) {
        text = shorter.trim();
    }
    text
}

fn without_leads(text: &str) -> &str {
    let mut text = text;
    while let Some(shorter) = LEADS
        .iter()
        .find_map(|lead| text.strip_prefix(lead)?.strip_prefix(' '))
    {
        text = shorter.trim();
    }
    text
}

impl Board {
    /** Carries out what a request asks of the drawings and answers it, in
    English. Nothing when it cannot be about them, such as "delete the sketch"
    with nothing drawn, or "erase the last line" with no drawing of that name. */
    pub fn obey(&self, request: &str, now: Instant) -> Option<&'static str> {
        match parse(request)? {
            Order::Clear => (self.erase_all(now) > 0).then_some("The drawings are gone."),
            Order::EraseLast => self.erase_last(now).then_some("Erased."),
            Order::Erase(name) => self.erase_shown(&name, now).then_some("Erased."),
            Order::BringBack => {
                (!self.bring_back(now).is_empty()).then_some("The drawings are back.")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, Figure, Line};

    #[test]
    fn clearing_is_understood_however_it_is_said() {
        for request in [
            "Please clear the drawings.",
            "clear drawings",
            "erase all the drawings",
            "Remove your drawings on my screen",
            "remove the drawings you made",
            "delete everything you drew",
            "clear what you drew on the screen",
            "get rid of those annotations",
            "Dendri, hide the drawing now",
            "wipe the sketch off my screen",
            "burahin mo ang drawing po",
            "burahin ang mga drawing",
            "alisin mo ang mga drawing sa screen",
            "tanggalin ang drawing mo",
        ] {
            assert_eq!(parse(request), Some(Order::Clear), "{request}");
        }
        for request in [
            "clear the screen",
            "Erase everything",
            "erase them",
            "burahin ang lahat",
        ] {
            assert_eq!(parse(request), Some(Order::Clear), "{request}");
        }
        assert_eq!(parse("erase it"), Some(Order::EraseLast));
        assert_eq!(
            parse("erase the red arrow"),
            Some(Order::Erase("red arrow".into()))
        );
        assert_eq!(parse("Bring the drawings back"), Some(Order::BringBack));
    }

    #[test]
    fn other_requests_are_left_alone() {
        for request in [
            "clear the browser history",
            "delete it",
            "remove the last row",
            "delete everything in Downloads",
            "clear the recycle bin",
            "hide the taskbar",
            "erase",
            "draw a cat",
            "clear the drawings and open Notepad",
        ] {
            assert_eq!(parse(request), None, "{request}");
        }
    }

    fn board(names: &[&str], now: Instant) -> Board {
        let board = Board::new(true);
        for name in names {
            let mut drawing = Drawing::new(
                name,
                Figure::Lines(vec![Line {
                    points: vec![[0.0, 0.0], [10.0, 20.0]],
                    ..Line::default()
                }]),
            );
            drawing.keep = true;
            board.add(drawing, now);
        }
        board
    }

    #[test]
    fn a_kept_drawing_is_cleared_without_a_model() {
        let now = Instant::now();
        let drawn = board(&["arrow", "route"], now);
        assert!(drawn.obey("erase the arrow", now).is_some());
        assert!(drawn.any_shown());
        assert!(drawn.obey("clear the screen", now).is_some());
        assert!(!drawn.any_shown());
        assert!(drawn.obey("bring back the drawings", now).is_some());
        assert!(drawn.any_shown());
    }

    #[test]
    fn what_was_drawn_at_once_is_erased_at_once() {
        let start = Instant::now();
        let drawn = board(&["note"], start);
        let later = start + std::time::Duration::from_secs(1);
        for name in ["circle", "arrow"] {
            drawn.add(Drawing::new(name, Figure::Lines(Vec::new())), later);
        }
        assert!(drawn.obey("erase it", later).is_some());
        assert!(drawn.erase_shown("note", later), "the older one stayed");
        assert!(!drawn.any_shown(), "both newer ones left");
        assert_eq!(drawn.obey("erase it", later), None);
    }

    #[test]
    fn a_request_about_something_else_is_not_answered() {
        let now = Instant::now();
        let drawn = board(&["arrow"], now);
        assert_eq!(drawn.obey("erase the drawings folder", now), None);
        assert_eq!(drawn.obey("erase the arrow keys section", now), None);
        assert!(drawn.any_shown());
        let empty = board(&[], now);
        assert_eq!(empty.obey("clear the screen", now), None);
        assert_eq!(empty.obey("erase it", now), None);
        assert_eq!(empty.obey("delete the sketch", now), None);
        assert_eq!(empty.obey("bring the drawings back", now), None);
    }
}
