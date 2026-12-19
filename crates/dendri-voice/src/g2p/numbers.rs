/*!
    Numbers as English words, the way they are read aloud: cardinals, ordinals,
    years, decimals, money and clock times. Each function returns the words in
    order; the lexicon turns each word into phonemes.
*/

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
/// Each scale word with the power of a thousand it names, largest first.
const SCALES: [(&str, u32); 4] = [
    ("trillion", 4),
    ("billion", 3),
    ("million", 2),
    ("thousand", 1),
];

/// Words for a whole number, such as "one hundred twenty three".
pub fn cardinal(number: u64) -> Vec<String> {
    let mut words = Vec::new();
    if number == 0 {
        words.push(ONES[0].to_owned());
        return words;
    }
    let mut rest = number;
    for (name, power) in SCALES {
        let unit = 1000_u64.pow(power);
        if rest >= unit {
            words.extend(cardinal(rest / unit));
            words.push(name.to_owned());
            rest %= unit;
        }
    }
    under_a_thousand(rest, &mut words);
    words
}

fn under_a_thousand(number: u64, words: &mut Vec<String>) {
    let hundreds = number / 100;
    let rest = number % 100;
    if hundreds > 0 {
        words.push(ONES[hundreds as usize].to_owned());
        words.push("hundred".to_owned());
    }
    if rest == 0 {
        return;
    }
    if rest < 20 {
        words.push(ONES[rest as usize].to_owned());
    } else {
        words.push(TENS[(rest / 10) as usize].to_owned());
        if !rest.is_multiple_of(10) {
            words.push(ONES[(rest % 10) as usize].to_owned());
        }
    }
}

/// Words for a place in order, such as "twenty third".
pub fn ordinal(number: u64) -> Vec<String> {
    let mut words = cardinal(number);
    if let Some(last) = words.last_mut() {
        *last = ordinal_word(last);
    }
    words
}

fn ordinal_word(word: &str) -> String {
    match word {
        "one" => "first".to_owned(),
        "two" => "second".to_owned(),
        "three" => "third".to_owned(),
        "five" => "fifth".to_owned(),
        "eight" => "eighth".to_owned(),
        "nine" => "ninth".to_owned(),
        "twelve" => "twelfth".to_owned(),
        _ => match word.strip_suffix('y') {
            Some(stem) => format!("{stem}ieth"),
            None => format!("{word}th"),
        },
    }
}

/** Words for a four digit year: "nineteen ninety nine", "nineteen oh five",
"two thousand five", "twenty twenty five". */
pub fn year(number: u64) -> Vec<String> {
    let high = number / 100;
    let low = number % 100;
    if !(1000..10_000).contains(&number) || (high.is_multiple_of(10) && low < 10) {
        return cardinal(number);
    }
    let mut words = cardinal(high);
    match low {
        0 => words.push("hundred".to_owned()),
        1..=9 => {
            words.push("oh".to_owned());
            words.extend(cardinal(low));
        }
        _ => words.extend(cardinal(low)),
    }
    words
}

/// Words for a number with a decimal point, read digit by digit after the point.
pub fn decimal(whole: &str, fraction: &str) -> Option<Vec<String>> {
    let mut words = if whole.is_empty() {
        Vec::new()
    } else {
        cardinal(whole.parse().ok()?)
    };
    words.push("point".to_owned());
    for digit in fraction.chars() {
        words.push(ONES[digit.to_digit(10)? as usize].to_owned());
    }
    Some(words)
}

/// Words for a clock time such as "10:30", "9:05" or "7:00".
pub fn clock(hours: u64, minutes: u64) -> Option<Vec<String>> {
    if hours > 24 || minutes > 59 {
        return None;
    }
    let mut words = cardinal(hours);
    match minutes {
        0 => words.push("o'clock".to_owned()),
        1..=9 => {
            words.push("oh".to_owned());
            words.extend(cardinal(minutes));
        }
        _ => words.extend(cardinal(minutes)),
    }
    Some(words)
}

/// A currency sign and the names of its main and small units.
pub fn currency(sign: char) -> Option<(&'static str, &'static str)> {
    match sign {
        '$' => Some(("dollar", "cent")),
        '£' => Some(("pound", "pence")),
        '€' => Some(("euro", "cent")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(words: Vec<String>) -> String {
        words.join(" ")
    }

    #[test]
    fn cardinals_read_naturally() {
        assert_eq!(said(cardinal(0)), "zero");
        assert_eq!(said(cardinal(15)), "fifteen");
        assert_eq!(said(cardinal(123)), "one hundred twenty three");
        assert_eq!(said(cardinal(2_005_000)), "two million five thousand");
        assert_eq!(said(cardinal(u64::MAX)).split(' ').next(), Some("eighteen"));
    }

    #[test]
    fn ordinals_change_only_the_last_word() {
        assert_eq!(said(ordinal(1)), "first");
        assert_eq!(said(ordinal(23)), "twenty third");
        assert_eq!(said(ordinal(40)), "fortieth");
        assert_eq!(said(ordinal(112)), "one hundred twelfth");
    }

    #[test]
    fn years_are_read_in_pairs() {
        assert_eq!(said(year(1999)), "nineteen ninety nine");
        assert_eq!(said(year(1905)), "nineteen oh five");
        assert_eq!(said(year(1900)), "nineteen hundred");
        assert_eq!(said(year(2005)), "two thousand five");
        assert_eq!(said(year(2025)), "twenty twenty five");
    }

    #[test]
    fn decimals_and_times() {
        assert_eq!(
            decimal("3", "14").map(said).as_deref(),
            Some("three point one four")
        );
        assert_eq!(decimal("", "5").map(said).as_deref(), Some("point five"));
        assert_eq!(clock(10, 30).map(said).as_deref(), Some("ten thirty"));
        assert_eq!(clock(9, 5).map(said).as_deref(), Some("nine oh five"));
        assert_eq!(clock(7, 0).map(said).as_deref(), Some("seven o'clock"));
        assert_eq!(clock(7, 75), None);
    }
}
