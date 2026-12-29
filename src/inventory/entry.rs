//! Reading parts the way people type them: `4k7, 100n film low, tl072`.

use std::cmp::Ordering;

use super::category;
use super::kind::{self, Kind};
use super::specs::{self, Rating, Specs};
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
    /// The group is one that the user chose.
    pub is_moved: bool,
    pub specs: Specs,
    /// What else was typed after the value, such as "radial".
    pub details: Vec<String>,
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
                is_moved: false,
                specs: Specs::default(),
                details: vec![],
            });
        }
        if let Some((taper, ohms)) = read_taper(first) {
            let mut details = owned(rest);
            details.retain(|word| !is_pot_word(word));
            let mut others = details.clone();
            let mut specs = Specs::take(POTS, &mut others);
            // "A100K audio" says it twice, but "B10K trimmer" doesn't.
            if let Some(kind) = specs.kind.filter(|kind| *kind != taper) {
                others.insert(0, kind.name.to_owned());
            }
            specs.kind = Some(taper);
            return Some(Self::component(POTS, ohms, specs, others));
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
            return Some(Self::with_details(value, unit, owned(details)));
        }
        let is_number = rest.is_empty()
            && first.len() >= 4
            && first.contains(|c: char| c.is_ascii_digit())
            && first.contains(|c: char| c.is_ascii_alphabetic());
        Some(Self::unknown(if is_number {
            first.to_uppercase()
        } else {
            words.join(" ")
        }))
    }

    /// A part that isn't on the lookup page.
    fn unknown(name: String) -> Self {
        Self {
            group: category::guess(&name).unwrap_or(OTHER),
            name,
            value: None,
            part: None,
            is_moved: false,
            specs: Specs::default(),
            details: vec![],
        }
    }

    /// Reads a part back from the database. A category that the user chose comes first, then
    /// that of the lookup page, then what the number looks like.
    pub fn stored(name: &str, category: Option<&str>) -> Option<Self> {
        let entry = Self::read(name)?;
        Some(match category {
            Some(category) => entry.moved_to(category),
            None => entry,
        })
    }

    /// The same part in another category. Parts with a value stay where they are.
    pub fn moved_to(mut self, category: &str) -> Self {
        let category = category::intern(category);
        if self.value.is_none() && self.group != category {
            self.group = category;
            self.is_moved = true;
        }
        self
    }

    /// A value, and what was written after it.
    pub(super) fn with_details(value: f64, unit: &str, mut details: Vec<String>) -> Self {
        let group = match unit {
            FARAD => CAPACITORS,
            HENRY => INDUCTORS,
            _ => {
                let says_pot = details.iter().any(|word| is_pot_word(word));
                let mut others = details.clone();
                let specs = Specs::take(POTS, &mut others);
                if says_pot || specs.kind.is_some() {
                    others.retain(|word| !is_pot_word(word));
                    return Self::component(POTS, value, specs, others);
                }
                RESISTORS
            }
        };
        let specs = Specs::take(group, &mut details);
        Self::component(group, value, specs, details)
    }

    /// Everything about a part with a value is in its name, which is all that is stored.
    fn component(group: &'static str, value: f64, specs: Specs, details: Vec<String>) -> Self {
        let kind = specs.kind;
        let written = units::format(
            value,
            match group {
                CAPACITORS => FARAD,
                INDUCTORS => HENRY,
                _ => OHM,
            },
        );
        let mut name = match (kind, kind.and_then(|kind| kind.letter)) {
            (_, Some(letter)) => {
                let marked = written.replace(['Ω', ' '], "").to_uppercase();
                format!("{letter}{marked}")
            }
            (Some(kind), None) => format!("{written} {}", kind.name),
            (None, None) if group == POTS => format!("{written} pot"),
            (None, None) => written,
        };
        let ratings = specs.ratings_text();
        for word in std::iter::once(&ratings).chain(&details) {
            if !word.is_empty() {
                name.push(' ');
                name.push_str(word);
            }
        }
        Self {
            name,
            group,
            value: Some(value),
            part: None,
            is_moved: false,
            specs,
            details,
        }
    }

    /// The same value with other specs. A resistor becomes a pot if the type is one of a pot.
    pub fn with(&self, specs: Specs, details: Vec<String>) -> Self {
        match self.value {
            Some(value) => {
                let group = specs.kind.map_or(self.group, |kind| kind.group);
                Self::component(group, value, specs, details)
            }
            None => self.clone(),
        }
    }

    pub fn with_kind(&self, kind: Option<&'static Kind>) -> Self {
        let specs = Specs {
            kind,
            ..self.specs.clone()
        };
        self.with(specs, self.details.clone())
    }

    /// Adds the specs that this part doesn't say yet.
    pub fn filled(&self, other: &Specs) -> Self {
        let mut specs = self.specs.clone();
        specs.fill(other);
        self.with(specs, self.details.clone())
    }

    /// The name without the specs, except for the letter on a pot.
    pub fn short_name(&self) -> String {
        if self.value.is_none() {
            return self.name.clone();
        }
        let kind = self.specs.kind.filter(|kind| kind.letter.is_some());
        let specs = Specs {
            kind,
            ..Specs::default()
        };
        let name = self.with(specs, self.details.clone()).name;
        match name.split_once(" pot") {
            Some((value, details)) if kind.is_none() && self.group == POTS => {
                format!("{value}{details}")
            }
            _ => name,
        }
    }

    /// The name, with a pot's taper in words as well.
    pub fn full_name(&self) -> String {
        match self.specs.kind.filter(|kind| kind.letter.is_some()) {
            Some(kind) => {
                let end = self.name.find(' ').unwrap_or(self.name.len());
                let (marking, rest) = self.name.split_at(end);
                format!("{marking} {}{rest}", kind.name)
            }
            None => self.name.clone(),
        }
    }

    pub fn is_trimmer(&self) -> bool {
        self.specs.kind.is_some_and(Kind::is_trimmer)
            || self.details.iter().any(|word| word == "trimmer")
    }

    pub(super) fn has_same_value(&self, other: &Self) -> bool {
        self.group == other.group && same_value(self.value, other.value)
    }

    /// Whether `other` has everything that was written about this one, apart from the type.
    pub(super) fn details_in(&self, other: &Self) -> bool {
        let has = |word: &String| {
            let mut words = other.details.iter();
            words.any(|found| found.eq_ignore_ascii_case(word))
        };
        self.details.iter().all(has)
    }

    /// Whether this is `typed`, or a version of it that says more: "10 kΩ metal film" for "10k".
    pub(super) fn is_version_of(&self, typed: &Self) -> bool {
        typed.has_same_value(self) && typed.details_in(self) && self.specs.includes(&typed.specs)
    }

    /// A part that goes by its name, even if that looks like a value.
    pub fn named(name: &str) -> Self {
        let read = Self::read(name).filter(|entry| entry.value.is_none());
        read.unwrap_or_else(|| Self::unknown(name.to_owned()))
    }

    /// Whether it should stay in sight while `query` is being typed.
    pub fn matches(&self, query: &str) -> bool {
        if Self::read(query).is_some_and(|wanted| wanted == *self || self.is_version_of(&wanted))
            || Specs::named(query)
                .iter()
                .any(|(group, wanted)| *group == self.group && self.specs.includes(wanted))
        {
            return true;
        }
        let kind = self.part.map_or("", |part| &part.kind);
        let text = format!("{} {} {kind}", self.full_name(), self.group).to_lowercase();
        let compact = self.name.replace(' ', "").to_lowercase();
        query.to_lowercase().split_whitespace().all(|word| {
            // "0.25w" is written as "1/4W".
            let rating = Rating::read(word).map(|(rating, value)| rating.write(value));
            if rating.is_some_and(|rating| text.contains(&rating.to_lowercase())) {
                return true;
            }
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
        // Specs alone are something to look for, not a part. A 6V6 isn't 6.6 volts, though.
        if !Specs::named(item).is_empty() && category::guess(item).is_none() {
            continue;
        }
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

fn owned(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

fn is_pot_word(word: &str) -> bool {
    ["pot", "pots", "potentiometer"].contains(&word.to_lowercase().as_str())
}

fn join(name: &str, details: &[&str]) -> String {
    let words: Vec<&str> = std::iter::once(name)
        .chain(details.iter().copied())
        .collect();
    words.join(" ")
}

fn same_value(a: Option<f64>, b: Option<f64>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if specs::is_same(a, b))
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
fn read_taper(word: &str) -> Option<(&'static Kind, f64)> {
    let taper = kind::from_letter(word.chars().next()?)?;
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
    let says_ohms = |next: &&str| {
        matches!(
            Rating::read(next),
            Some((Rating::Tolerance | Rating::Power, _))
        ) || [RESISTORS, POTS]
            .iter()
            .any(|group| Specs::take(group, &mut owned(rest)).kind.is_some())
    };
    if rest.first().is_some_and(|next| !says_ohms(next)) {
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
            (
                &["10k mf 1%", "10k 1% metal film", "10 K Metal 1%"],
                "10 kΩ metal film 1%",
                RESISTORS,
            ),
            (
                &["10k 0.25W 1% mf", "10k metal film 1/4 1%"],
                "10 kΩ metal film 1% 1/4W",
                RESISTORS,
            ),
            (&["470 1/2W"], "470 Ω 1/2W", RESISTORS),
            (&["10u 25 V", "10uF 25v"], "10 µF 25V", CAPACITORS),
            (&["b100k 1/2w dual"], "B100K 1/2W dual", POTS),
            (&["10mH 500mA"], "10 mH 500mA", INDUCTORS),
            (&["470 carbon"], "470 Ω carbon film", RESISTORS),
            (&["100n film", "0.1u box film"], "100 nF film", CAPACITORS),
            (&["10u 25V elco"], "10 µF electrolytic 25V", CAPACITORS),
            (&["100k log", "a100k", "100k audio pot"], "A100K", POTS),
            (&["100k rev log", "C100K reverse audio"], "C100K", POTS),
            (&["100k lin dual"], "B100K dual", POTS),
            (&["100k pot"], "100 kΩ pot", POTS),
            (&["10k trim pot"], "10 kΩ trimmer", POTS),
            (&["B10K trimmer"], "B10K trimmer", POTS),
            (&["red LED"], "red LED", "LEDs"),
            (&["9 pin socket"], "9 pin socket", "Jacks and connectors"),
            (&["5mm red LED"], "5mm red LED", "LEDs"),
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
            ("1n60", "1N60", "Diodes and photocells"),
            ("2n5089", "2N5089", "Bipolar transistors"),
            ("2n5060", "2N5060", OTHER),
            ("k170", "K170", "JFETs and MOSFETs"),
            ("4558", "4558", "Op-amps"),
            ("4136", "4136", "Op-amps"),
            ("4066", "4066", "Logic, switching and timing"),
            ("c1815", "C1815", "Bipolar transistors"),
            ("ss9018", "SS9018", "Bipolar transistors"),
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
    fn changes_the_type_and_keeps_the_rest() {
        let kind = |name| kind::named(name).next();
        let change = |text, name| {
            let entry = Entry::read(text).unwrap().with_kind(kind(name));
            assert_eq!(Entry::read(&entry.name).unwrap().specs, entry.specs);
            (entry.short_name(), entry.name)
        };
        let expected = |short: &str, name: &str| (short.to_owned(), name.to_owned());
        assert_eq!(
            change("10k carbon 5%", "mf"),
            expected("10 kΩ", "10 kΩ metal film 5%")
        );
        assert_eq!(change("100k", "log"), expected("A100K", "A100K"));
        assert_eq!(change("B10K", "trim"), expected("10 kΩ", "10 kΩ trimmer"));
        assert_eq!(change("B10K", "?"), expected("10 kΩ", "10 kΩ pot"));
        assert_eq!(change("100n film", "?"), expected("100 nF", "100 nF"));
        let full = Entry::read("a100k 1/4W dual").unwrap().full_name();
        assert_eq!(full, "A100K audio 1/4W dual");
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
        assert!(read("metal film").is_empty());
        assert!(read("16V").is_empty());
        assert_eq!(names("6v6"), ["6v6"]);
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
        for query in ["mf", "metal film", "10k met", "10k", "film"] {
            assert!(shows("10k metal film 1%", query), "{query}");
        }
        assert!(!shows("10k metal film", "10k carbon"));
        assert!(shows("100n polyester", "film"));
        assert!(shows("b100k", "linear"));
        assert!(shows("b100k", "lin"));
        assert!(!shows("a100k", "linear"));
        for query in ["1%", "0.25w", "mf 1%", "10k 1/4W"] {
            assert!(shows("10k mf 1% 1/4W", query), "{query}");
        }
        assert!(!shows("10k mf 1%", "mf 5%"));
        assert!(!shows("4k7", "47n"));
        assert!(!shows("47n", "47k"));
    }
}
