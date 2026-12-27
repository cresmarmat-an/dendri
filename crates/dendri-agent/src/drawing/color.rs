//! Colors as people and models write them: `red`, `light blue`, `#f80` or `#FF880080`.

use dendri_core::Rgba;

use super::color_names::NAMES;

/// Reads a color name or hex value; `None` when it is neither.
pub fn parse(text: &str) -> Option<Rgba> {
    let text = text.trim();
    match text.strip_prefix('#') {
        Some(hex) => parse_hex(hex),
        None => parse_name(text),
    }
}

/// A CSS color name, with or without spaces and in any case.
fn parse_name(text: &str) -> Option<Rgba> {
    let name: String = text
        .chars()
        .filter(|letter| !letter.is_whitespace() && *letter != '-' && *letter != '_')
        .flat_map(char::to_lowercase)
        .collect();
    let index = NAMES.binary_search_by(|(known, _)| (*known).cmp(&name));
    let (_, [r, g, b]) = NAMES[index.ok()?];
    Some(Rgba::new(r, g, b, u8::MAX))
}

/// `RGB`, `RGBA`, `RRGGBB` or `RRGGBBAA` without the leading `#`.
fn parse_hex(hex: &str) -> Option<Rgba> {
    let digits: Vec<u8> = hex
        .chars()
        .map(|digit| {
            digit
                .to_digit(16)
                .and_then(|value| u8::try_from(value).ok())
        })
        .collect::<Option<_>>()?;
    let channels: Vec<u8> = match digits.len() {
        3 | 4 => digits.iter().map(|digit| digit * 17).collect(),
        6 | 8 => digits
            .chunks(2)
            .map(|pair| pair[0] * 16 + pair[1])
            .collect(),
        _ => return None,
    };
    let alpha = channels.get(3).copied().unwrap_or(u8::MAX);
    Some(Rgba::new(channels[0], channels[1], channels[2], alpha))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_sorted_so_every_one_is_found() {
        assert!(NAMES.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for (name, [r, g, b]) in NAMES {
            assert_eq!(parse(name), Some(Rgba::new(*r, *g, *b, 255)), "{name}");
        }
    }

    #[test]
    fn people_write_colors_many_ways() {
        let light_blue = Some(Rgba::new(0xAD, 0xD8, 0xE6, 255));
        assert_eq!(parse("Light Blue"), light_blue);
        assert_eq!(parse(" light-blue "), light_blue);
        assert_eq!(parse("#f80"), Some(Rgba::new(255, 136, 0, 255)));
        assert_eq!(parse("#FF8800"), Some(Rgba::new(255, 136, 0, 255)));
        assert_eq!(parse("#FF880080"), Some(Rgba::new(255, 136, 0, 128)));
        assert_eq!(parse("#f808"), Some(Rgba::new(255, 136, 0, 136)));
    }

    #[test]
    fn what_is_not_a_color_is_refused() {
        for text in [
            "",
            "#",
            "#12",
            "#12345",
            "#gggggg",
            "blurple",
            "#\u{e9}\u{e9}\u{e9}",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
