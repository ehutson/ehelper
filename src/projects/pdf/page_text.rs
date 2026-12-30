//! The text of a page, and where each word of it is on the paper.

use std::ops::Range;

use eframe::egui::{Pos2, Rect, pos2, vec2};

#[derive(Debug, Default)]
pub struct PageText {
    /// In reading order, with the spaces and line ends to copy.
    pub text: String,
    words: Vec<Word>,
}

#[derive(Debug, PartialEq)]
struct Word {
    /// In bytes of the text.
    range: Range<usize>,
    /// In points from the top left of the page.
    rect: Rect,
    /// Words with the same number are on one line.
    line: usize,
}

impl PageText {
    /// `places` is what `pdftotext -bbox-layout` writes. It has the words of `text` in
    /// the same order, but not which of them belong together, such as V and CC in VCC.
    pub fn new(text: String, places: &str) -> Self {
        let mut words = vec![];
        let (mut line, mut at) = (0, 0);
        for row in places.lines().map(str::trim) {
            if row.starts_with("<line ") {
                line += 1;
            }
            let Some((rect, word)) = parse_word(row) else {
                continue;
            };
            let rest = &text[at..];
            let start = at + (rest.len() - rest.trim_start().len());
            // The hyphen of a word that continues on the next line isn't in the text.
            let whole = word.strip_suffix(['-', '\u{ad}', '\u{2010}']);
            let found = [Some(word.as_str()), whole]
                .into_iter()
                .flatten()
                .find(|word| !word.is_empty() && text[start..].starts_with(word));
            if let Some(found) = found {
                at = start + found.len();
                words.push(Word {
                    range: start..at,
                    rect,
                    line,
                });
            }
        }
        Self { text, words }
    }

    /// Whether there is a word at this place.
    pub fn is_on_word(&self, at: Pos2) -> bool {
        self.words.iter().any(|word| word.rect.contains(at))
    }

    /// The place in the text that is nearest to a place on the page.
    pub fn nearest(&self, at: Pos2) -> usize {
        self.nearest_word(at).map_or(0, |word| self.cut(word, at))
    }

    /// The whole word at a place.
    pub fn word(&self, at: Pos2) -> Range<usize> {
        let Some(word) = self.nearest_word(at) else {
            return 0..0;
        };
        // Pieces of a word in another font, such as V and CC, are separate here.
        let text = &self.text;
        let start = text[..word.range.start].rfind(char::is_whitespace);
        let start = start.map_or(0, |space| text.ceil_char_boundary(space + 1));
        let end = text[word.range.end..].find(char::is_whitespace);
        start..end.map_or(text.len(), |space| word.range.end + space)
    }

    /// The whole line at a place.
    pub fn line(&self, at: Pos2) -> Range<usize> {
        let Some(line) = self.nearest_word(at).map(|word| word.line) else {
            return 0..0;
        };
        let mut words = self.words.iter().filter(|word| word.line == line);
        let first = words.next().map_or(0..0, |word| word.range.clone());
        first.start..words.next_back().map_or(first.end, |word| word.range.end)
    }

    /// The rectangles that cover a part of the text, one for each line.
    pub fn rects(&self, range: &Range<usize>) -> Vec<Rect> {
        let mut rects: Vec<(usize, Rect)> = vec![];
        let words = self.words.iter();
        for word in words.filter(|w| w.range.start < range.end && range.start < w.range.end) {
            let rect = self.part(word, range);
            match rects.last_mut() {
                Some((line, last)) if *line == word.line => *last = last.union(rect),
                _ => rects.push((word.line, rect)),
            }
        }
        rects.into_iter().map(|(_, rect)| rect).collect()
    }

    fn nearest_word(&self, at: Pos2) -> Option<&Word> {
        let distance = |word: &&Word| {
            // Beside a line belongs to that line, even if a longer one is close by.
            let away = (at - word.rect.clamp(at)) * vec2(1.0, 4.0);
            away.length_sq()
        };
        self.words
            .iter()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }

    /// Poppler only says where whole words are, so the letters are placed by their
    /// usual widths. That is close enough to point between two of them.
    fn edges(&self, word: &Word) -> Vec<(usize, f32)> {
        let mut edges = vec![(word.range.start, 0.0)];
        let mut width = 0.0;
        for (at, c) in self.text[word.range.clone()].char_indices() {
            width += usual_width(c);
            edges.push((word.range.start + at + c.len_utf8(), width));
        }
        for (_, edge) in &mut edges {
            *edge = word.rect.left() + *edge / width * word.rect.width();
        }
        edges
    }

    fn is_upright(&self, word: &Word) -> bool {
        // The title beside a graph is turned. A single letter is often taller than wide.
        word.rect.height() <= 1.5 * word.rect.width()
            || self.text[word.range.clone()].chars().nth(1).is_none()
            || self.text[word.range.clone()]
                .chars()
                .all(|c| usual_width(c) < 0.4)
    }

    /// The gap between letters that is nearest to a place.
    fn cut(&self, word: &Word, at: Pos2) -> usize {
        if !self.is_upright(word) {
            return if at.y > word.rect.center().y {
                word.range.start
            } else {
                word.range.end
            };
        }
        let edges = self.edges(word);
        let nearest = edges
            .iter()
            .min_by(|a, b| (a.1 - at.x).abs().total_cmp(&(b.1 - at.x).abs()));
        nearest.map_or(word.range.start, |(cut, _)| *cut)
    }

    fn part(&self, word: &Word, range: &Range<usize>) -> Rect {
        let is_whole = range.start <= word.range.start && word.range.end <= range.end;
        if is_whole || !self.is_upright(word) {
            return word.rect;
        }
        let edges = self.edges(word);
        let left = edges.iter().rev().find(|(at, _)| *at <= range.start);
        let right = edges.iter().find(|(at, _)| *at >= range.end);
        let mut rect = word.rect;
        rect.min.x = left.map_or(rect.min.x, |(_, x)| *x);
        rect.max.x = right.map_or(rect.max.x, |(_, x)| *x);
        rect
    }
}

/// Reads a line such as `<word xMin="1" yMin="2" xMax="3" yMax="4">10k</word>`.
fn parse_word(row: &str) -> Option<(Rect, String)> {
    let row = row.strip_prefix("<word ")?.strip_suffix("</word>")?;
    let (places, word) = row.split_once('>')?;
    let mut sides = places.split('"').skip(1).step_by(2).map(str::parse);
    let mut side = || sides.next()?.ok();
    let (left, top, right, bottom) = (side()?, side()?, side()?, side()?);
    let word = word
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let rect = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
    Some((rect, word))
}

/// The width of a letter in Helvetica, relative to its size.
fn usual_width(c: char) -> f32 {
    match c {
        'i' | 'j' | 'l' | '\'' | '|' => 0.22,
        ' ' | '.' | ',' | ':' | ';' | '/' | '\\' | '!' | 'I' | 'f' | 't' | '[' | ']' => 0.28,
        '(' | ')' | '-' | 'r' | '"' | '°' => 0.33,
        'c' | 'k' | 's' | 'v' | 'x' | 'y' | 'z' | 'J' => 0.5,
        'm' | 'M' | 'W' | '%' => 0.85,
        'w' | 'A'..='Z' | '&' | 'Ω' => 0.7,
        _ => 0.56,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> PageText {
        let row = |x: f32, y: f32, width: f32, word: &str| {
            let (right, bottom) = (x + width, y + 10.0);
            format!(
                "<word xMin=\"{x}\" yMin=\"{y}\" xMax=\"{right}\" yMax=\"{bottom}\">{word}</word>"
            )
        };
        let places = [
            "<page width=\"612.0\" height=\"792.0\">".to_owned(),
            "<line xMin=\"10\" yMin=\"10\" xMax=\"94\" yMax=\"20\">".to_owned(),
            row(10.0, 10.0, 7.0, "V"),
            row(17.0, 12.0, 14.0, "CC"),
            row(40.0, 10.0, 30.0, "&lt;0000"),
            row(80.0, 10.0, 14.0, "am-"),
            "</line>".to_owned(),
            "<line xMin=\"10\" yMin=\"30\" xMax=\"40\" yMax=\"40\">".to_owned(),
            row(10.0, 30.0, 30.0, "plifier"),
            "</line>".to_owned(),
        ];
        PageText::new("VCC <0000 amplifier\n".to_owned(), &places.join("\n"))
    }

    #[test]
    fn a_word_in_pieces_is_one_word() {
        let page = page();
        let word = |x, y| &page.text[page.word(pos2(x, y))];
        assert_eq!(word(12.0, 15.0), "VCC");
        assert_eq!(word(50.0, 15.0), "<0000");
        assert_eq!(word(20.0, 35.0), "amplifier");
        assert_eq!(&page.text[page.line(pos2(50.0, 15.0))], "VCC <0000 am");
        assert!(page.is_on_word(pos2(12.0, 15.0)));
        assert!(!page.is_on_word(pos2(200.0, 15.0)));
    }

    #[test]
    fn points_between_letters() {
        let page = page();
        // Five letters of the same width.
        let cut = page.nearest(pos2(52.5, 15.0));
        assert_eq!(&page.text[..cut], "VCC <0");
        assert_eq!(
            page.nearest(pos2(500.0, 500.0)),
            "VCC <0000 amplifier".len()
        );
        let rects = page.rects(&(cut..cut + 1));
        assert_eq!(rects.len(), 1);
        assert!((rects[0].left() - 52.0).abs() < 0.01 && (rects[0].right() - 58.0).abs() < 0.01);
    }

    #[test]
    fn covers_each_line_separately() {
        let page = page();
        let at = page.text.find("amplifier").unwrap();
        let rects = page.rects(&(at..at + "amplifier".len()));
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[1].top(), 30.0);
        assert_eq!(page.rects(&(0..3)).len(), 1);
    }

    #[test]
    fn an_empty_page_has_nothing_to_select() {
        let page = PageText::default();
        assert_eq!(page.nearest(pos2(1.0, 1.0)), 0);
        assert_eq!(page.word(pos2(1.0, 1.0)), 0..0);
    }
}
