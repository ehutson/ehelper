//! The parts that a schematic needs, and which of them are at hand.

use super::entry::{CAPACITORS, POTS};
use super::kind::{self, Kind};
use super::specs::Rating;
use super::{Entry, Item, Level, Specs};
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
    /// The type isn't written in the schematic, but follows from the footprint or symbol.
    pub is_type_guessed: bool,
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
                Reading::Needs(entry, is_type_guessed) => {
                    let known = needs.parts.iter_mut().find(|need| need.entry == entry);
                    match known {
                        Some(need) => {
                            need.references.push(reference);
                            need.is_type_guessed &= is_type_guessed;
                        }
                        None => needs.parts.push(Need {
                            entry,
                            references: vec![reference],
                            is_type_guessed,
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
            let found = match self.fit(&item.entry) {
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
            self.entry.full_name()
        )
    }

    fn fit(&self, item: &Entry) -> Option<Fit> {
        // A guess is no reason to doubt a part that is listed without its type.
        if self.is_type_guessed && item.specs.kind.is_none() {
            return fit(&self.entry.with_kind(None), item);
        }
        fit(&self.entry, item)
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
    /// And whether its type is a guess.
    Needs(Entry, bool),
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
        Shape::Resistor => with_value(value, OHM),
        Shape::Capacitor => with_value(value, FARAD),
        Shape::Inductor => with_value(value, HENRY),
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
    let Some(entry) = entry else {
        return Reading::Unclear;
    };
    if entry.value.is_none() {
        return Reading::Needs(entry, false);
    }
    let entry = entry.filled(&specs_in_fields(part, entry.group));
    match guess_kind(part, entry.group).filter(|_| entry.specs.kind.is_none()) {
        Some(kind) => Reading::Needs(entry.with_kind(Some(kind)), true),
        None => Reading::Needs(entry, false),
    }
}

/// The type and ratings that are written in fields of their own.
fn specs_in_fields(part: &Part, group: &str) -> Specs {
    let mut specs = Specs::default();
    for (name, value) in &part.fields {
        let name = name.to_lowercase();
        let rating = match name.as_str() {
            "type" | "dielectric" | "material" | "composition" | "technology" | "taper" => {
                let mut words = value.split_whitespace().map(str::to_owned).collect();
                specs.kind = specs.kind.or(kind::take(group, &mut words));
                continue;
            }
            "tolerance" => Rating::Tolerance,
            "power" | "wattage" | "watts" | "power rating" => Rating::Power,
            "voltage" | "voltage rating" | "rated voltage" => Rating::Voltage,
            "current" | "current rating" | "rated current" => Rating::Current,
            _ => continue,
        };
        if let Some(value) = rating.read_field(value) {
            specs.ratings.insert(rating, value);
        }
    }
    specs
}

/// What a capacitor usually is in KiCad's own footprints and symbols.
fn guess_kind(part: &Part, group: &str) -> Option<&'static Kind> {
    if group != CAPACITORS {
        return None;
    }
    let footprint = part.field("Footprint").unwrap_or_default();
    let (library, footprint) = footprint.split_once(':').unwrap_or(("", footprint));
    let starts = |start| footprint.starts_with(start);
    let name = if library.contains("Tantal") || footprint.contains("Tantal") {
        "tantalum"
    } else if starts("CP_") {
        "electrolytic"
    } else if starts("C_Disc") || library == "Capacitor_SMD" && starts("C_") {
        "ceramic"
    } else if starts("C_Rect") {
        "film"
    } else if part.symbol.ends_with(":C_Polarized") {
        "electrolytic"
    } else {
        return None;
    };
    kind::named(name).find(|kind| kind.group == group)
}

/// `100n/50V` as "100 nF 50V".
fn with_value(text: &str, unit: &str) -> Option<Entry> {
    let value = part_value(text, unit)?;
    let mut details = vec![];
    if units::parse(text, unit).is_err() {
        for word in text.split([' ', ',', ';', '_', '(', ')']) {
            let mut word = word;
            // "100n/50V" is two words, but "1/4W" is one.
            while Rating::read(word).is_none()
                && let Some((first, rest)) = word.split_once('/')
            {
                details.push(first.to_owned());
                word = rest;
            }
            details.push(word.to_owned());
        }
        details.retain(|word| !word.is_empty());
        details.remove(0);
    }
    Some(Entry::with_details(value, unit, details))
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
    if need.has_same_value(item) {
        return fit_details(need, item);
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
    if need.is_trimmer() != item.is_trimmer() {
        return None;
    }
    // Any resistor will do if no type is asked for, but a pot's taper always matters.
    let is_known = need.group != POTS || need.specs.kind.is_some();
    Some(
        if is_known && item.specs.will_do_for(&need.specs) && need.details_in(item) {
            Fit::Same
        } else {
            Fit::Similar
        },
    )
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
    let goes_by_words = |entry: &Entry| entry.value.is_none() && entry.part.is_none();
    if !goes_by_words(need) || !goes_by_words(item) {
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
            ("R1", "Device:R", "10k/1/4W", &two, Some("10 kΩ 1/4W")),
            ("R1", "Device:R", "4k7_1%", &two, Some("4.7 kΩ 1%")),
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
            ("10u 16V", "10u 25V", Some(Fit::Same)),
            ("10u 25V", "10u 16V", Some(Fit::Similar)),
            ("10k 5% 1/4W", "10k mf 1% 1/2W", Some(Fit::Same)),
            ("10k 1/2W", "10k 1/4W", Some(Fit::Similar)),
            ("A500K", "A500K", Some(Fit::Same)),
            ("A500K", "B500K", Some(Fit::Similar)),
            ("100k pot", "B100K", Some(Fit::Similar)),
            ("B100K", "100k trimmer", None),
            ("10k trimmer", "10k trimmer", Some(Fit::Same)),
            ("B100K dual", "B100K", Some(Fit::Similar)),
            ("10k", "10k metal film", Some(Fit::Same)),
            ("10k metal film", "10k", Some(Fit::Similar)),
            ("10k metal film", "10k carbon", Some(Fit::Similar)),
            ("100n film", "100n polyester", Some(Fit::Same)),
            ("100n polyester", "100n film", Some(Fit::Similar)),
            ("10u electrolytic", "10u bipolar", Some(Fit::Same)),
            ("10u bipolar", "10u electrolytic", Some(Fit::Similar)),
            ("10k trimmer", "10k multi-turn trimmer", Some(Fit::Same)),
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
    fn takes_the_type_from_fields_and_footprints() {
        let need = |symbol: &str, value: &str, field: (&str, &str)| {
            let mut part = part("C1", symbol, value, &["", ""]);
            part.fields.insert(field.0.to_owned(), field.1.to_owned());
            needs(vec![part]).parts.remove(0)
        };
        let from = |footprint| need("Device:C", "100n", ("Footprint", footprint));
        for (footprint, name) in [
            ("Capacitor_THT:C_Rect_L7.2mm_W2.5mm_P5.00mm", "100 nF film"),
            (
                "Capacitor_THT:C_Disc_D5.0mm_W2.5mm_P5.00mm",
                "100 nF ceramic",
            ),
            (
                "Capacitor_THT:CP_Radial_D5.0mm_P2.00mm",
                "100 nF electrolytic",
            ),
            (
                "Capacitor_THT:CP_Radial_Tantal_D5.5mm_P5.00mm",
                "100 nF tantalum",
            ),
            ("Capacitor_SMD:C_0805_2012Metric", "100 nF ceramic"),
            ("Capacitor_THT:C_Axial_L12.0mm", "100 nF"),
        ] {
            assert_eq!(from(footprint).entry.name, name);
        }
        let film = from("Capacitor_THT:C_Rect_L7.2mm_W2.5mm_P5.00mm");
        let fit = |need: &Need, item| need.fit(&Entry::read(item).unwrap());
        assert!(film.is_type_guessed);
        assert_eq!(fit(&film, "100n"), Some(Fit::Same));
        assert_eq!(fit(&film, "100n mylar"), Some(Fit::Same));
        assert_eq!(fit(&film, "100n ceramic"), Some(Fit::Similar));

        let rated = need("Device:C", "100n", ("Voltage", "50"));
        assert_eq!(rated.entry.name, "100 nF 50V");
        let written = need("Device:C", "100n", ("Dielectric", "C0G"));
        assert_eq!(written.entry.name, "100 nF C0G");
        assert!(!written.is_type_guessed);
        assert_eq!(fit(&written, "100n"), Some(Fit::Similar));
        assert_eq!(
            need("Device:C_Polarized", "10u", ("", "")).entry.name,
            "10 µF electrolytic"
        );
    }

    #[test]
    fn prefers_the_best_match() {
        let need = Need {
            entry: Entry::read("10k").unwrap(),
            references: vec!["R1".into()],
            is_type_guessed: false,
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
