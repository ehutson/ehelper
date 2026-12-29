//! The parts that a schematic needs, and which of them are at hand.

use super::entry::{CAPACITORS, INDUCTORS, OTHER, POTS, RESISTORS};
use super::{Entry, Item, Level};
use crate::parts;
use crate::simulation::circuit::{Circuit, Part};
use crate::simulation::matching::{HENRY, Shape, shape};
use crate::simulation::setup::{Taper, part_value, pot_value};
use crate::units::{self, FARAD, OHM};

/// What to buy or find for a schematic, each part once.
#[derive(Debug, Default)]
pub struct Needs {
    pub parts: Vec<Need>,
    /// Parts whose value doesn't say what to look for, such as a jack called "Input".
    pub unclear: Vec<Unclear>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Need {
    pub entry: Entry,
    /// Where it is used: "R1", "R4".
    pub references: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unclear {
    pub reference: String,
    pub value: String,
}

/// How a need compares with the inventory.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Match<'a> {
    Have(&'a Item),
    Low(&'a Item),
    /// Something close, which may or may not do.
    Similar(&'a Item),
    /// Not listed, or listed as out.
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fit {
    Same,
    Similar,
}

impl Needs {
    pub fn of(circuit: &Circuit) -> Self {
        let mut needs = Self::default();
        for part in circuit.parts.iter().filter(|part| !part.not_bought) {
            let reference = part.reference.clone();
            match read(part) {
                Reading::Needs(entry) => {
                    let known = needs.parts.iter_mut().find(|need| need.entry == entry);
                    match known {
                        Some(need) => need.references.push(reference),
                        None => needs.parts.push(Need {
                            entry,
                            references: vec![reference],
                        }),
                    }
                }
                Reading::Unclear => needs.unclear.push(Unclear {
                    reference,
                    value: part.value.clone(),
                }),
                Reading::NotAPart => {}
            }
        }
        needs.parts.sort_by(|a, b| a.entry.compare(&b.entry));
        needs
    }
}

impl Need {
    pub fn compare<'a>(&self, items: &'a [Item]) -> Match<'a> {
        let mut best = Match::Missing;
        for item in items.iter().filter(|item| item.level != Level::Out) {
            let found = match fit(&self.entry, &item.entry) {
                Some(Fit::Same) if item.level == Level::Have => Match::Have(item),
                Some(Fit::Same) => Match::Low(item),
                Some(Fit::Similar) => Match::Similar(item),
                None => continue,
            };
            if found.rank() < best.rank() {
                best = found;
            }
        }
        best
    }

    /// Such as `3× 10 kΩ (R4, R5, R7)`.
    pub fn line(&self) -> String {
        let references = self.references.join(", ");
        format!(
            "{}× {} ({references})",
            self.references.len(),
            self.entry.name
        )
    }
}

impl Match<'_> {
    fn rank(self) -> u8 {
        match self {
            Self::Have(_) => 0,
            Self::Low(_) => 1,
            Self::Similar(_) => 2,
            Self::Missing => 3,
        }
    }
}

enum Reading {
    Needs(Entry),
    Unclear,
    /// Only there for KiCad's own simulation.
    NotAPart,
}

fn read(part: &Part) -> Reading {
    let value = part.value.trim();
    let symbol = part.symbol.rsplit(':').next().unwrap_or_default();
    let is_led = symbol.to_uppercase().contains("LED") || part.reference.starts_with("LED");
    // KiCad fills in the symbol's name until a value is typed.
    let is_unset = value.is_empty()
        || value == "~"
        || value.starts_with("${")
        || value.eq_ignore_ascii_case(symbol) && parts::find(value).is_none();
    let entry = match shape(part) {
        Shape::KicadSource => return Reading::NotAPart,
        _ if is_led => {
            let text = if is_unset {
                "LED".to_owned()
            } else if value.to_lowercase().contains("led") || parts::find(value).is_some() {
                value.replace('_', " ")
            } else {
                format!("{value} LED")
            };
            Some(Entry::named(&text))
        }
        _ if is_unset => None,
        Shape::Resistor => with_value(value, OHM, RESISTORS),
        Shape::Capacitor => with_value(value, FARAD, CAPACITORS),
        Shape::Inductor => with_value(value, HENRY, INDUCTORS),
        Shape::Pot => pot(value, symbol, part.pins.len()),
        Shape::Switch => {
            let lower = value.to_lowercase();
            let says_what = lower.contains("pdt") || lower.contains("pst");
            says_what.then(|| Entry::named(&value.replace('_', " ")))
        }
        Shape::Fuse | Shape::Battery | Shape::Connector => None,
        Shape::Active(_) => value
            .split(['/', ','])
            .next()
            .and_then(Entry::read)
            // A ferrite bead marked 100R isn't a resistor.
            .filter(|entry| entry.value.is_none()),
    };
    entry.map_or(Reading::Unclear, Reading::Needs)
}

/// `100n/50V` as "100 nF 50V".
fn with_value(text: &str, unit: &str, group: &'static str) -> Option<Entry> {
    let value = part_value(text, unit)?;
    let mut name = units::format(value, unit);
    if units::parse(text, unit).is_err() {
        let words = text.split([' ', '/', ',', ';', '_', '(', ')']);
        for detail in words.filter(|word| !word.is_empty()).skip(1) {
            name = format!("{name} {detail}");
        }
    }
    Some(Entry {
        name,
        group,
        value: Some(value),
        part: None,
    })
}

fn pot(text: &str, symbol: &str, pins: usize) -> Option<Entry> {
    let (ohms, taper) = pot_value(text)?;
    let lower = text.to_lowercase();
    let first = lower.split([' ', '/', ',', '(']).find(|t| !t.is_empty())?;
    let says_taper = first.starts_with(['a', 'b', 'c'])
        || first.ends_with(['a', 'b', 'c'])
        || ["lin", "log", "audio", "rev"]
            .iter()
            .any(|word| lower.contains(word));
    let value = units::format(ohms, OHM);
    let mut name = if symbol.to_uppercase().contains("TRIM") {
        format!("{value} trimmer")
    } else if says_taper {
        let letter = match taper {
            Taper::Log => 'A',
            Taper::Linear => 'B',
            Taper::ReverseLog => 'C',
        };
        format!("{letter}{}", value.replace(' ', ""))
    } else {
        format!("{value} pot")
    };
    if pins >= 6 {
        name.push_str(" dual");
    }
    Entry::read(&name)
}

/// Whether `item` will do where `need` is asked for.
fn fit(need: &Entry, item: &Entry) -> Option<Fit> {
    if need == item {
        return Some(Fit::Same);
    }
    if let (Some(wanted), Some(value)) = (need.value, item.value) {
        let is_same = need.group == item.group && (wanted - value).abs() <= wanted.abs() * 1e-6;
        return is_same.then(|| fit_details(need, item)).flatten();
    }
    if need.value.is_some() || item.value.is_some() {
        return None;
    }
    if need.part.is_some() || item.part.is_some() || need.name.contains(char::is_numeric) {
        return fit_number(need, item).or_else(|| fit_words(need, item));
    }
    fit_words(need, item)
}

/// For parts of the same value. "10 kΩ 1%" will do for "10 kΩ", but maybe not the other way.
fn fit_details(need: &Entry, item: &Entry) -> Option<Fit> {
    let details = |entry: &Entry| -> Vec<String> {
        let words = entry.name.split_whitespace();
        // The unit is a word of its own, except in "B100K".
        let has_taper = entry.name.starts_with(|c: char| c.is_ascii_alphabetic());
        words
            .skip(if has_taper { 1 } else { 2 })
            .map(str::to_lowercase)
            .collect()
    };
    let (mut wanted, found) = (details(need), details(item));
    if need.group == POTS {
        let is_trimmer = |words: &[String]| words.iter().any(|word| word.starts_with("trim"));
        if is_trimmer(&wanted) != is_trimmer(&found) {
            return None;
        }
        let taper = |entry: &Entry| entry.name.chars().next().filter(char::is_ascii_alphabetic);
        if !is_trimmer(&wanted) && (taper(need).is_none() || taper(need) != taper(item)) {
            return Some(Fit::Similar);
        }
        wanted.retain(|word| word != "pot" && !word.starts_with("trim"));
    }
    let has_all = wanted.iter().all(|word| found.contains(word));
    Some(if has_all { Fit::Same } else { Fit::Similar })
}

/// For part numbers. A maker's prefix and a package suffix don't matter: LM7805CT is a 7805.
fn fit_number(need: &Entry, item: &Entry) -> Option<Fit> {
    let number = |entry: &Entry| {
        let first = entry.name.split_whitespace().next();
        parts::simplify(first.unwrap_or_default())
    };
    let (wanted, found) = (number(need), number(item));
    if wanted == found || parts::is_suffixed(&found, &wanted) {
        return Some(Fit::Same);
    }
    if parts::is_suffixed(&wanted, &found) {
        return Some(Fit::Similar);
    }
    let part = need.part?;
    if !item.part.is_some_and(|other| std::ptr::eq(other, part)) {
        return None;
    }
    // The page can cover different parts, such as 7805 and 7812 or TIP41 and TIP42.
    if last_digits(&wanted) != last_digits(&found) {
        return None;
    }
    let only_adds_letters = found.split_once(&wanted).is_some_and(|(before, after)| {
        let is_letters = |text: &str| text.chars().all(|c| c.is_ascii_alphabetic());
        before.len() <= 3 && is_letters(before) && is_letters(after)
    });
    // P2N2222A has its pins the other way around than PN2222A.
    if only_adds_letters && part.conflicting_package().is_none() {
        Some(Fit::Same)
    } else {
        Some(Fit::Similar)
    }
}

fn last_digits(number: &str) -> &str {
    let number = number.trim_end_matches(|c: char| !c.is_ascii_digit());
    let start = number.rfind(|c: char| !c.is_ascii_digit());
    &number[start.map_or(0, |index| index + 1)..]
}

/// For things such as "red LED", which "5mm red LED" is as well.
fn fit_words(need: &Entry, item: &Entry) -> Option<Fit> {
    if need.group != OTHER || item.group != OTHER {
        return None;
    }
    let words = |entry: &Entry| -> Vec<String> {
        let name = entry.name.to_lowercase();
        let words = name.split(|c: char| !c.is_alphanumeric());
        words
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let (wanted, found) = (words(need), words(item));
    let has_all = !wanted.is_empty() && wanted.iter().all(|word| found.contains(word));
    has_all.then_some(Fit::Same)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::circuit::Pin;

    fn part(reference: &str, symbol: &str, value: &str, pins: &[&str]) -> Part {
        let pins = pins.iter().enumerate().map(|(index, name)| Pin {
            number: (index + 1).to_string(),
            name: (*name).to_owned(),
            ..Pin::default()
        });
        Part {
            reference: reference.to_owned(),
            symbol: symbol.to_owned(),
            value: value.to_owned(),
            pins: pins.collect(),
            ..Part::default()
        }
    }

    fn needs(parts: Vec<Part>) -> Needs {
        Needs::of(&Circuit {
            parts,
            ..Circuit::default()
        })
    }

    fn name(part: Part) -> Option<String> {
        let needs = needs(vec![part]).parts;
        needs.first().map(|need| need.entry.name.clone())
    }

    #[test]
    fn reads_values_by_the_kind_of_part() {
        let two = ["", ""];
        let three = ["1", "2", "3"];
        for (reference, symbol, value, pins, expected) in [
            ("R1", "Device:R", "4990", &two[..], Some("4.99 kΩ")),
            ("R1", "Device:R", "10k 1%", &two, Some("10 kΩ 1%")),
            ("R1", "Device:R", "R", &two, None),
            ("C1", "Device:C", "100N/50V", &two, Some("100 nF 50V")),
            // Nobody can tell whether this is in microfarads.
            ("C1", "Device:C", "0.1", &two, None),
            ("L1", "Device:L", "10mH", &two, Some("10 mH")),
            (
                "RV1",
                "Device:R_Potentiometer",
                "A500k Drive",
                &three,
                Some("A500K"),
            ),
            (
                "RV1",
                "Device:R_Potentiometer",
                "100k lin",
                &three,
                Some("B100K"),
            ),
            (
                "RV1",
                "Device:R_Potentiometer",
                "100k",
                &three,
                Some("100 kΩ pot"),
            ),
            (
                "RV1",
                "Device:R_Potentiometer_Trim",
                "10k",
                &three,
                Some("10 kΩ trimmer"),
            ),
            ("D1", "Device:LED", "Red", &["K", "A"], Some("Red LED")),
            ("D1", "Device:LED", "LED", &["K", "A"], Some("LED")),
            ("D1", "Device:D", "1n4148", &["K", "A"], Some("1N4148")),
            ("D1", "Device:D", "D", &["K", "A"], None),
            ("SW1", "Switch:SW_3PDT", "3PDT", &["1"; 9], Some("3PDT")),
            ("SW1", "Switch:SW_3PDT", "Bypass", &["1"; 9], None),
            ("J1", "Connector_Audio:AudioJack2", "Input", &two, None),
            ("FB1", "Device:FerriteBead", "100R", &two, None),
        ] {
            let found = name(part(reference, symbol, value, pins));
            assert_eq!(found.as_deref(), expected, "{symbol} {value}");
        }
    }

    #[test]
    fn counts_parts_and_leaves_out_what_is_not_fitted() {
        let mut unfitted = part("R9", "Device:R", "1M", &["", ""]);
        unfitted.not_bought = true;
        let needs = needs(vec![
            part("C1", "Device:C", "1n", &["", ""]),
            part("J1", "Connector:Jack", "Input", &["", ""]),
            part("R1", "Device:R", "10k", &["", ""]),
            part("R2", "Device:R", "10000", &["", ""]),
            unfitted,
        ]);
        let lines: Vec<_> = needs.parts.iter().map(Need::line).collect();
        assert_eq!(lines, ["2× 10 kΩ (R1, R2)", "1× 1 nF (C1)"]);
        assert_eq!(needs.unclear.len(), 1);
        assert_eq!(needs.unclear[0].reference, "J1");
    }

    #[test]
    fn knows_what_will_do() {
        for (need, item, expected) in [
            ("10k", "10k 1%", Some(Fit::Same)),
            ("10k 1%", "10k", Some(Fit::Similar)),
            ("10k", "10n", None),
            ("10k", "10k trimmer", None),
            ("10u 16V", "10u 25V", Some(Fit::Similar)),
            ("A500K", "A500K", Some(Fit::Same)),
            ("A500K", "B500K", Some(Fit::Similar)),
            ("100k pot", "B100K", Some(Fit::Similar)),
            ("B100K", "100k trimmer", None),
            ("10k trimmer", "10k trimmer", Some(Fit::Same)),
            ("B100K dual", "B100K", Some(Fit::Similar)),
            ("TL072", "TL072CP", Some(Fit::Same)),
            ("TL072CP", "TL072", Some(Fit::Similar)),
            ("TL072", "TL074", None),
            ("4013", "CD4013BE", Some(Fit::Same)),
            ("7805", "LM7805CT", Some(Fit::Same)),
            // On one page, but not the same part.
            ("7805", "7812", None),
            ("TIP41C", "TIP42C", None),
            ("2N3055", "MJ2955", None),
            ("CD4049", "CD4050", None),
            // Another package, or another pin order.
            ("J201", "MMBFJ201", Some(Fit::Similar)),
            ("2N2222", "P2N2222A", Some(Fit::Similar)),
            ("MPF102", "MPF102", Some(Fit::Same)),
            ("MPF102", "MPF102G", Some(Fit::Same)),
            ("red LED", "5mm red LED", Some(Fit::Same)),
            ("red LED", "green LED", None),
            ("3PDT", "3PDT footswitch", Some(Fit::Same)),
        ] {
            let read = |text| Entry::read(text).unwrap();
            assert_eq!(fit(&read(need), &read(item)), expected, "{need}, {item}");
        }
    }

    #[test]
    fn prefers_the_best_match() {
        let need = Need {
            entry: Entry::read("10k").unwrap(),
            references: vec!["R1".into()],
        };
        let item = |text, level| Item {
            entry: Entry::read(text).unwrap(),
            level,
        };
        let mut items = vec![item("10k", Level::Out)];
        assert_eq!(need.compare(&items), Match::Missing);
        items.push(item("10k 1%", Level::Low));
        assert!(matches!(need.compare(&items), Match::Low(_)));
        items.push(item("10k 5%", Level::Have));
        assert!(matches!(need.compare(&items), Match::Have(found) if found == &items[2]));
    }
}
