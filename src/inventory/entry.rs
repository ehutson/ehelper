//! Reading parts the way people type them: `4k7, 100n film low, tl072`.

use std::cmp::Ordering;

use crate::calculators::Series;
use crate::parts::{self, Part};
use crate::units::{self, FARAD, OHM};

const HENRY: &str = "H";
pub(super) const RESISTORS: &str = "Resistors";
pub(super) const POTS: &str = "Pots and trimmers";
pub(super) const CAPACITORS: &str = "Capacitors";
pub(super) const INDUCTORS: &str = "Inductors";
pub(super) const OTHER: &str = "Other parts";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Have,
    Low,
    Out,
}

impl Level {
    pub const ALL: [Self; 3] = [Self::Have, Self::Low, Self::Out];

    pub fn name(self) -> &'static str {
        match self {
            Self::Have => "Have",
            Self::Low => "Low",
            Self::Out => "Out",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|level| level.name().eq_ignore_ascii_case(name))
    }
}

/// A part as it is listed. The same part always gets the same name, however it was typed.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub group: &'static str,
    /// In ohms, farads or henries.
    pub value: Option<f64>,
    /// Its page under "Look up parts".
    pub part: Option<&'static Part>,
}

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.name.to_lowercase() == other.name.to_lowercase()
    }
}

impl Entry {
    /// Reads one part. Reading an entry's own name gives the same entry.
    pub fn read(text: &str) -> Option<Self> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let (first, rest) = words.split_first()?;
        if let Some(part) = parts::find(first) {
            return Some(Self {
                name: join(&first.to_uppercase(), rest),
                group: &part.group,
                value: None,
                part: Some(part),
            });
        }
        if let Some((taper, ohms)) = read_taper(first) {
            let value = units::format(ohms, OHM).replace(['Ω', ' '], "");
            let details: Vec<_> = rest.iter().copied().filter(|word| *word != "pot").collect();
            return Some(Self {
                name: join(&format!("{taper}{}", value.to_uppercase()), &details),
                group: POTS,
                value: Some(ohms),
                part: None,
            });
        }
        // "4.7 kΩ" is one value in two words.
        let split = rest
            .split_first()
            .filter(|_| first.parse::<f64>().is_ok())
            .and_then(|(unit, rest)| Some((read_value(&format!("{first}{unit}"))?, rest)));
        let value = split
            .or_else(|| Some((read_value(first)?, rest)))
            .or_else(|| Some(((read_bare_ohms(first, rest)?, OHM), rest)));
        if let Some(((value, unit), details)) = value {
            let is_pot = details.iter().any(|word| {
                ["pot", "potentiometer", "trimmer", "trimpot", "trim"]
                    .contains(&word.to_lowercase().as_str())
            });
            return Some(Self {
                name: join(&units::format(value, unit), details),
                group: match unit {
                    FARAD => CAPACITORS,
                    HENRY => INDUCTORS,
                    _ if is_pot => POTS,
                    _ => RESISTORS,
                },
                value: Some(value),
                part: None,
            });
        }
        let is_number = rest.is_empty()
            && first.len() >= 4
            && first.contains(|c: char| c.is_ascii_digit())
            && first.contains(|c: char| c.is_ascii_alphabetic());
        Some(Self {
            name: if is_number {
                first.to_uppercase()
            } else {
                words.join(" ")
            },
            group: OTHER,
            value: None,
            part: None,
        })
    }

    /// A part that goes by its name, even if that looks like a value.
    pub fn named(name: &str) -> Self {
        let read = Self::read(name).filter(|entry| entry.value.is_none());
        read.unwrap_or_else(|| Self {
            name: name.to_owned(),
            group: OTHER,
            value: None,
            part: None,
        })
    }

    /// Whether it should stay in sight while `query` is being typed.
    pub fn matches(&self, query: &str) -> bool {
        if let Some(wanted) = Self::read(query)
            && (wanted == *self
                || (wanted.value.is_some()
                    && wanted.name.split_whitespace().count() <= 2
                    && wanted.group == self.group
                    && same_value(wanted.value, self.value)))
        {
            return true;
        }
        let kind = self.part.map_or("", |part| &part.kind);
        let text = format!("{} {} {kind}", self.name, self.group).to_lowercase();
        let compact = self.name.replace(' ', "").to_lowercase();
        query.to_lowercase().split_whitespace().all(|word| {
            text.contains(word) || compact.contains(word) || schematic(&compact).starts_with(word)
        })
    }

    pub fn compare(&self, other: &Self) -> Ordering {
        let (a, b) = (self.order(), other.order());
        a.0.cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    }

    /// Lists resistors first, and values from small to large.
    fn order(&self) -> (usize, f64, String) {
        let group = [RESISTORS, POTS, CAPACITORS, INDUCTORS]
            .iter()
            .position(|group| *group == self.group)
            .unwrap_or(if self.group == OTHER { 5 } else { 4 });
        // Within the same place, the group name keeps each kind of chip together.
        let name = format!("{}\n{}", self.group, self.name.to_lowercase());
        (group, self.value.unwrap_or(0.0), name)
    }
}

/// Reads a list separated by commas or line breaks, or by spaces if every word is a part of its
/// own. A part can be followed by "low" or "out".
pub fn read(text: &str) -> Vec<(Entry, Level)> {
    let mut found: Vec<(Entry, Level)> = Vec::new();
    for item in text.split([',', ';', '\n']) {
        let mut words: Vec<&str> = item.split_whitespace().collect();
        let mut level = Level::Have;
        if words.len() > 1
            && let Some(typed) = words.last().and_then(|word| Level::from_name(word))
        {
            level = typed;
            words.pop();
        }
        let is_list = words
            .iter()
            .all(|word| read_value(word).is_some() || parts::find(word).is_some());
        let items = if is_list {
            words.into_iter().map(str::to_owned).collect()
        } else {
            vec![words.join(" ")]
        };
        for entry in items.iter().filter_map(|item| Entry::read(item)) {
            found.retain(|(other, _)| *other != entry);
            found.push((entry, level));
        }
    }
    found
}

fn join(name: &str, details: &[&str]) -> String {
    let words: Vec<&str> = std::iter::once(name)
        .chain(details.iter().copied())
        .collect();
    words.join(" ")
}

fn same_value(a: Option<f64>, b: Option<f64>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if (a - b).abs() <= a.abs() * 1e-6)
}

/// `4.7kω` as `4k7ω`.
fn schematic(name: &str) -> String {
    let Some((whole, rest)) = name.split_once('.') else {
        return name.to_owned();
    };
    let digits = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let (fraction, rest) = rest.split_at(digits);
    match rest.chars().next() {
        Some(prefix) => {
            let prefix = if prefix == 'µ' { 'u' } else { prefix };
            format!("{whole}{prefix}{fraction}")
        }
        None => name.to_owned(),
    }
}

/// Reads `B100K` and `A1M`, the way pots are marked.
fn read_taper(word: &str) -> Option<(char, f64)> {
    let taper = word.chars().next()?.to_ascii_uppercase();
    if !matches!(taper, 'A'..='C' | 'W') {
        return None;
    }
    let (ohms, unit) = read_value(&word[1..])?;
    (unit == OHM && ohms >= 100.0).then_some((taper, ohms))
}

/// Reads a value that shows what it is: `4k7`, `100n`, `10mH`.
///
/// Stricter than [`units::parse`], because diodes and transistors look much like values:
/// `1n4148` isn't 1.4148 nF and `K170` isn't 170 Ω.
fn read_value(word: &str) -> Option<(f64, &'static str)> {
    let number = word
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(word.len());
    let (number, rest) = word.split_at(number);
    let prefix = rest.chars().next()?;
    let fraction = rest[prefix.len_utf8()..]
        .chars()
        .take_while(char::is_ascii_digit)
        .count();
    if number.is_empty() && (prefix != 'R' || fraction < 2) {
        return None;
    }
    if fraction > if prefix == 'n' { 1 } else { 2 } {
        return None;
    }
    let is_meg = rest
        .get(..3)
        .is_some_and(|start| start.eq_ignore_ascii_case("meg"));
    let value = match prefix {
        _ if is_meg => (units::parse(word, OHM).ok()?, OHM),
        'p' | 'n' | 'u' | 'µ' | 'μ' | 'm' if rest.ends_with(HENRY) => {
            (units::parse(word, HENRY).ok()?, HENRY)
        }
        'p' | 'n' | 'u' | 'µ' | 'μ' => (units::parse(word, FARAD).ok()?, FARAD),
        'P' | 'N' | 'U' if rest.len() == 2 && rest.ends_with('F') => {
            let word = format!("{number}{}", prefix.to_ascii_lowercase());
            (units::parse(&word, FARAD).ok()?, FARAD)
        }
        'R' | 'k' | 'K' | 'M' | 'Ω' | '\u{2126}' | 'o' | 'O' => {
            (units::parse(word, OHM).ok()?, OHM)
        }
        _ => return None,
    };
    (value.0 > 0.0 || value.1 == OHM).then_some(value)
}

/// A number alone is a resistor if it is a value they come in, so `470` is but `4558` isn't.
fn read_bare_ohms(word: &str, rest: &[&str]) -> Option<f64> {
    if rest.first().is_some_and(|next| !next.ends_with(['%', 'W'])) {
        return None;
    }
    let ohms: f64 = word.parse().ok()?;
    (ohms.is_finite() && Series::E24.contains(ohms)).then_some(ohms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(text: &str) -> (String, &'static str) {
        let entry = Entry::read(text).unwrap();
        (entry.name, entry.group)
    }

    #[test]
    fn one_part_has_one_name() {
        for (texts, name, group) in [
            (
                &["4k7", "4.7k", "4.7 kΩ", "4700", "4.7 K"][..],
                "4.7 kΩ",
                RESISTORS,
            ),
            (&["47n", "0.047u", "47 nF", "47NF"], "47 nF", CAPACITORS),
            (&["R22", "0R22"], "0.22 Ω", RESISTORS),
            (&["470", "470R", "470 ohm"], "470 Ω", RESISTORS),
            (&["1M", "1meg"], "1 MΩ", RESISTORS),
            (&["10k 1%"], "10 kΩ 1%", RESISTORS),
            (&["10u 25V"], "10 µF 25V", CAPACITORS),
            (&["100uH", "100 µH"], "100 µH", INDUCTORS),
            (&["b100k", "B100K pot"], "B100K", POTS),
            (&["a2M2"], "A2.2M", POTS),
            (&["10k trimmer"], "10 kΩ trimmer", POTS),
            (&["tl072cp"], "TL072CP", "Op-amps"),
            (&["red LED"], "red LED", OTHER),
            (&["9 pin socket"], "9 pin socket", OTHER),
            (&["5mm red LED"], "5mm red LED", OTHER),
        ] {
            for text in texts {
                assert_eq!(listed(text), (name.to_owned(), group), "{text}");
            }
            assert_eq!(listed(name), (name.to_owned(), group), "read again");
        }
    }

    #[test]
    fn part_numbers_are_not_values() {
        for (text, name, group) in [
            ("1n4148", "1N4148", "Diodes and photocells"),
            ("1n60", "1N60", OTHER),
            ("2n5089", "2N5089", "Bipolar transistors"),
            ("2n5060", "2N5060", OTHER),
            ("k170", "K170", OTHER),
            ("4558", "4558", "Op-amps"),
            ("4136", "4136", OTHER),
            ("4066", "4066", "Logic, switching and timing"),
            ("c1815", "C1815", "Bipolar transistors"),
            ("10 2N3904", "10 2N3904", OTHER),
        ] {
            assert_eq!(listed(text), (name.to_owned(), group));
        }
        assert!(Entry::read("  ").is_none());
        // Characters of several bytes in odd places.
        for text in ["µ", "Ω", "é100k", "10é", "10µé", "Aµ"] {
            assert!(Entry::read(text).is_some());
        }
    }

    #[test]
    fn reads_lists() {
        let read = |text| -> Vec<_> {
            read(text)
                .into_iter()
                .map(|(entry, level)| (entry.name, level))
                .collect()
        };
        let expected = [
            ("10 kΩ".to_owned(), Level::Have),
            ("100 nF film".to_owned(), Level::Low),
            ("TL072".to_owned(), Level::Out),
        ];
        assert_eq!(read("10k, 100n film low,,tl072 OUT"), expected);
        assert_eq!(read("10k\n100n film low\ntl072 out"), expected);
        let names = |text| -> Vec<_> { read(text).into_iter().map(|(name, _)| name).collect() };
        assert_eq!(names("10k 47n tl072"), ["10 kΩ", "47 nF", "TL072"]);
        assert_eq!(names("100u 16V"), ["100 µF 16V"]);
        assert_eq!(names("100u 16"), ["100 µF 16"]);
        assert_eq!(read("4k7, 4.7k low"), [("4.7 kΩ".to_owned(), Level::Low)]);
        assert!(read(" , ").is_empty());
    }

    #[test]
    fn finds_parts_while_typing() {
        let shows = |name: &str, query| Entry::read(name).unwrap().matches(query);
        for query in ["4", "4.7", "4k", "4k7", "4700", "resist"] {
            assert!(shows("4k7", query), "{query}");
        }
        assert!(shows("10k 1%", "10k"));
        assert!(shows("2u2", "2u2"));
        assert!(shows("tl072", "07"));
        assert!(shows("tl072", "dual op"));
        assert!(!shows("10k 1%", "10k 5%"));
        assert!(!shows("4k7", "47n"));
        assert!(!shows("47n", "47k"));
    }
}
