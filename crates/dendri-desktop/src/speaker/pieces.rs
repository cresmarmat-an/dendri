/*!
    Cuts a line into pieces that are made one after the other. Nearly every
    sentence is made whole, which keeps its natural rise and fall. The first one
    after a silence is cut at a comma or the like when it is long, so Dendri
    starts talking while the rest is still being made.
*/

/** Longest piece made at once, in characters. Nearly every sentence fits, so
it is made whole; a longer one is cut where a short pause already belongs. */
const PIECE_CHARS: usize = 220;
/// Shortest piece worth its own pause, so a line is never cut into scraps.
const MIN_PIECE_CHARS: usize = 40;
/// Longest sentence made whole when it breaks the silence, in characters.
const WHOLE_FIRST_CHARS: usize = 60;
/// Shortest part such a sentence is cut into.
const MIN_FIRST_CHARS: usize = 20;
/// Marks a spoken line may be cut after, where a short pause already belongs.
const CLAUSE_MARKS: &str = ",;:\u{2014}";

/** Cuts a line into pieces of at most `PIECE_CHARS`: after a clause mark
where it can, else at a space, never mid-word, and never leaving a piece
shorter than `MIN_PIECE_CHARS`. Lines that fit stay whole, except that a
long one that `starts` speech after a silence gives up its first part early. */
pub fn pieces(line: &str, starts: bool) -> Vec<String> {
    let chars: Vec<char> = line.trim().chars().collect();
    let mut found = Vec::new();
    let mut start = 0;
    if let Some(cut) = starts.then(|| first_cut(&chars)).flatten() {
        found.push(chars[..=cut].iter().collect());
        start = after_spaces(&chars, cut + 1);
    }
    while chars.len() - start > PIECE_CHARS {
        let Some(cut) = cut_point(&chars, start, PIECE_CHARS) else {
            break;
        };
        found.push(
            chars[start..=cut]
                .iter()
                .collect::<String>()
                .trim()
                .to_owned(),
        );
        start = after_spaces(&chars, cut + 1);
    }
    let rest: String = chars[start..].iter().collect();
    if !rest.trim().is_empty() {
        found.push(rest.trim().to_owned());
    }
    found
}

/// Where a long sentence that breaks the silence may be cut, the earliest place there is.
fn first_cut(chars: &[char]) -> Option<usize> {
    if chars.len() <= WHOLE_FIRST_CHARS {
        return None;
    }
    (MIN_FIRST_CHARS - 1..chars.len().saturating_sub(MIN_FIRST_CHARS)).find(|&at| {
        CLAUSE_MARKS.contains(chars[at]) && chars.get(at + 1).is_some_and(|c| c.is_whitespace())
    })
}

/// The first place from `at` on that holds no space.
fn after_spaces(chars: &[char], at: usize) -> usize {
    chars[at..]
        .iter()
        .position(|c| !c.is_whitespace())
        .map_or(chars.len(), |spaces| at + spaces)
}

/// Where the piece starting at `start` ends: the index of its last character.
fn cut_point(chars: &[char], start: usize, limit: usize) -> Option<usize> {
    let fits = |at: usize| {
        at + 1 - start >= MIN_PIECE_CHARS
            && chars.len() - (at + 1) >= MIN_PIECE_CHARS
            && chars.get(at + 1).is_some_and(|c| c.is_whitespace())
    };
    let window = start..(start + limit).min(chars.len());
    window
        .clone()
        .rev()
        .find(|&at| CLAUSE_MARKS.contains(chars[at]) && fits(at))
        .or_else(|| {
            window
                .rev()
                .find(|&at| !chars[at].is_whitespace() && fits(at))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_stay_whole_and_only_very_long_ones_are_cut() {
        assert_eq!(pieces("  Done.  ", false), ["Done."]);
        let line = "I opened the settings page for you, found the display section, \
                    and turned the night light on so the screen is warmer tonight.";
        assert_eq!(
            pieces(line, false),
            [line],
            "commas no longer cut a sentence"
        );
        let long = format!("{line} {line} {line}").replace(". ", ", ");
        let cut = pieces(&long, false);
        assert!(cut.len() >= 2);
        assert_eq!(cut.join(" "), long);
        for piece in &cut {
            let length = piece.chars().count();
            assert!(
                (MIN_PIECE_CHARS..=PIECE_CHARS).contains(&length),
                "{piece:?}"
            );
        }
        assert!(
            cut[0].ends_with(','),
            "long sentences are cut after a clause mark"
        );
    }

    #[test]
    fn a_line_without_marks_is_cut_at_spaces_and_never_mid_word() {
        let words = "word ".repeat(120);
        let cut = pieces(&words, false);
        assert!(cut.iter().all(|piece| piece.chars().count() <= PIECE_CHARS));
        assert!(cut
            .iter()
            .all(|piece| piece.split(' ').all(|w| w == "word")));
        assert_eq!(cut.join(" "), words.trim());
        let one_word = "a".repeat(400);
        assert_eq!(pieces(&one_word, false), std::slice::from_ref(&one_word));
    }

    #[test]
    fn numbers_with_commas_are_not_cut() {
        let line = format!("{} 1,000,000 dollars were moved.", "Exactly ".repeat(30));
        assert!(pieces(&line, false)
            .iter()
            .all(|piece| !piece.starts_with("000")));
    }

    #[test]
    fn a_long_sentence_that_breaks_the_silence_starts_with_a_short_part() {
        let line = "I opened the settings page for you, found the display section, \
                    and turned the night light on.";
        assert_eq!(
            pieces(line, true),
            [
                "I opened the settings page for you,",
                "found the display section, and turned the night light on."
            ]
        );
        for whole in [
            "I moved it, as you asked.",
            "Well, this one has its only comma too close to the start of the line to cut there.",
            "This one has its only comma too close to the end of the line to be cut, sorry.",
            "This one has a number such as 1,000,000 in it and no other comma anywhere at all.",
        ] {
            assert_eq!(pieces(whole, true), [whole]);
        }
    }
}
