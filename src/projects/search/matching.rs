//! Finding words in a text, however they were typed or typeset.

use std::ops::Range;

/// Shorter queries match nearly everything.
const MIN_LENGTH: usize = 2;

/// What to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query(String);

impl Query {
    /// `None` if there is too little to look for.
    pub fn new(typed: &str) -> Option<Self> {
        let folded = Folded::new(typed.trim()).text;
        (folded.chars().count() >= MIN_LENGTH).then_some(Self(folded))
    }

    /// Where the query is in a text, in bytes, up to `limit` times.
    pub fn find(&self, text: &str, limit: usize) -> Vec<Range<usize>> {
        let folded = Folded::new(text);
        let matches = folded.text.match_indices(&self.0).take(limit);
        matches
            .map(|(at, found)| {
                let last = folded.origin[at + found.len() - 1] as usize;
                let length = text[last..].chars().next().map_or(0, char::len_utf8);
                folded.origin[at] as usize..last + length
            })
            .collect()
    }
}

/// A text in which everything that should match is the same.
struct Folded {
    text: String,
    /// Where the character behind each byte starts in the original.
    origin: Vec<u32>,
}

impl Folded {
    fn new(original: &str) -> Self {
        let mut folded = Self {
            text: String::with_capacity(original.len()),
            origin: Vec::with_capacity(original.len()),
        };
        for (at, c) in original.char_indices() {
            match c {
                // A phrase can continue on the next line.
                _ if c.is_whitespace() => {
                    if !folded.text.ends_with(' ') {
                        folded.push(at, ' ');
                    }
                }
                // Soft hyphens and marks without a width.
                '\u{ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}' => {}
                // Both micro signs, because 10uF is how it is typed.
                'µ' | 'μ' => folded.push(at, 'u'),
                '\u{2010}'..='\u{2015}' | '−' => folded.push(at, '-'),
                '‘' | '’' => folded.push(at, '\''),
                '“' | '”' => folded.push(at, '"'),
                'ﬀ' => folded.push_all(at, "ff"),
                'ﬁ' => folded.push_all(at, "fi"),
                'ﬂ' => folded.push_all(at, "fl"),
                'ﬃ' => folded.push_all(at, "ffi"),
                'ﬄ' => folded.push_all(at, "ffl"),
                // This also makes the ohm sign and the Greek letter the same.
                _ => c.to_lowercase().for_each(|c| folded.push(at, c)),
            }
        }
        folded
    }

    fn push_all(&mut self, at: usize, text: &str) {
        text.chars().for_each(|c| self.push(at, c));
    }

    fn push(&mut self, at: usize, c: char) {
        self.text.push(c);
        self.origin.resize(self.text.len(), at as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(query: &str, text: &'a str) -> Vec<&'a str> {
        let query = Query::new(query).unwrap();
        let ranges = query.find(text, 10);
        ranges.into_iter().map(|range| &text[range]).collect()
    }

    #[test]
    fn small_differences_do_not_matter() {
        assert_eq!(found("tl072", "a TL072, two TL072s"), ["TL072", "TL072"]);
        assert_eq!(found("input  bias", "Input\n  bias"), ["Input\n  bias"]);
        assert_eq!(found("10uf", "10µF 10μF 10uF"), ["10µF", "10μF", "10uF"]);
        assert_eq!(found("5 Ω", "5 \u{2126}"), ["5 \u{2126}"]);
        assert_eq!(found("-5 v", "\u{2212}5 V"), ["\u{2212}5 V"]);
        assert_eq!(found("filter", "a ﬁlter"), ["ﬁlter"]);
        assert_eq!(found("ampli", "am\u{ad}pli"), ["am\u{ad}pli"]);
        assert_eq!(found("größe", "GRÖSSE Größe"), ["Größe"]);
        assert_eq!(found("a.c", "abc a.c"), ["a.c"], "not a pattern");
    }

    #[test]
    fn a_letter_is_not_enough() {
        assert_eq!(Query::new(" a "), None);
        assert_eq!(Query::new("  "), None);
        assert!(Query::new("5V").is_some());
    }
}
