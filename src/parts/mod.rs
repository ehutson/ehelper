//! Looking up parts: pin orders, key values and datasheets.
//!
//! The built-in parts live in `catalog/*.toml`. Every pin order and value sits under the datasheet
//! it came from, so nothing can be added there without a source. The user's own parts and changes
//! are in the database.

mod changes;
mod drawing;
mod form;
pub mod ui;

use std::cell::Cell;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

pub use changes::Changes;

static BUILT_IN: LazyLock<Vec<Part>> = LazyLock::new(|| {
    [
        include_str!("catalog/op_amps.toml"),
        include_str!("catalog/bjts.toml"),
        include_str!("catalog/fets.toml"),
        include_str!("catalog/diodes.toml"),
        include_str!("catalog/audio_ics.toml"),
        include_str!("catalog/power.toml"),
        include_str!("catalog/logic.toml"),
    ]
    .into_iter()
    .flat_map(|text| read_catalog(text).expect("the built-in part list is valid"))
    .collect()
});

thread_local! {
    /// The built-in parts with the user's changes. [`Changes`] sets it, and pages that hold a
    /// part must look it up again after that. Only the thread that draws the window uses it.
    static ALL: Cell<&'static [&'static Part]> =
        Cell::new(Vec::leak(BUILT_IN.iter().collect()));
}

/// Every part, in the order the page lists them.
pub fn all() -> &'static [&'static Part] {
    ALL.get()
}

/// The categories in use, in the order the page lists them.
pub fn groups() -> Vec<&'static str> {
    let mut groups: Vec<&str> = Vec::new();
    for part in all() {
        if !groups.contains(&part.group.as_str()) {
            groups.push(&part.group);
        }
    }
    groups
}

/// The parts of one category. The user's own parts are kept in this form too.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile {
    group: String,
    #[serde(rename = "part")]
    parts: Vec<Part>,
}

fn read_catalog(text: &str) -> Result<Vec<Part>, toml::de::Error> {
    let file: CatalogFile = toml::from_str(text)?;
    let mut parts = file.parts;
    for part in &mut parts {
        part.group.clone_from(&file.group);
    }
    Ok(parts)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    #[default]
    BuiltIn,
    /// Built in, and then changed by the user.
    Changed,
    Own,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    #[serde(skip)]
    pub group: String,
    #[serde(skip)]
    pub origin: Origin,
    pub name: String,
    /// Other numbers that this entry covers.
    #[serde(default)]
    pub aliases: Vec<String>,
    pub kind: String,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default, rename = "datasheet")]
    pub datasheets: Vec<Datasheet>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Datasheet {
    pub maker: String,
    /// The exact part, where the entry covers several that differ.
    pub version: Option<String>,
    pub document: String,
    pub url: String,
    #[serde(default)]
    pub values: Vec<(String, String)>,
    #[serde(default, rename = "pinout")]
    pub pinouts: Vec<Pinout>,
}

impl Datasheet {
    /// Who made it and, if it matters, which version it is for.
    pub fn title(&self) -> String {
        let version = self.version.as_deref().unwrap_or_default();
        format!("{} {version}", self.maker).trim().to_owned()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pinout {
    pub package: Package,
    /// The name of each pin, starting at pin 1.
    pub pins: Vec<String>,
    #[serde(default)]
    pub source: PinSource,
}

impl Pinout {
    /// The body and its pins from left to right, whichever side the maker counts from.
    fn drawn_order(&self) -> (Package, Vec<&str>) {
        let pins = self.pins.iter().map(String::as_str);
        match self.package {
            Package::Sot32 => (Package::To126, pins.rev().collect()),
            package => (package, pins.collect()),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PinSource {
    #[default]
    Datasheet,
    /// The datasheet only has a drawing, so the order is from KiCad's symbol library.
    Kicad,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Package {
    #[serde(rename = "TO-92")]
    To92,
    #[serde(rename = "TO-126")]
    To126,
    /// The same body as the TO-126, but ST counts its pins from the other side.
    #[serde(rename = "SOT-32")]
    Sot32,
    #[serde(rename = "TO-220")]
    To220,
    #[serde(rename = "TO-220-5")]
    To220x5,
    #[serde(rename = "TO-220-11")]
    To220x11,
    #[serde(rename = "TO-18")]
    To18,
    #[serde(rename = "TO-3")]
    To3,
    #[serde(rename = "SOT-23")]
    Sot23,
    #[serde(rename = "DIP-8")]
    Dip8,
    #[serde(rename = "DIP-14")]
    Dip14,
    #[serde(rename = "DIP-16")]
    Dip16,
    #[serde(rename = "Axial diode")]
    AxialDiode,
    /// Listed instead of drawn.
    Other,
}

impl Package {
    pub const ALL: [Self; 14] = [
        Self::To92,
        Self::To126,
        Self::Sot32,
        Self::To220,
        Self::To220x5,
        Self::To220x11,
        Self::To18,
        Self::To3,
        Self::Sot23,
        Self::Dip8,
        Self::Dip14,
        Self::Dip16,
        Self::AxialDiode,
        Self::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::To92 => "TO-92",
            Self::To126 => "TO-126",
            Self::Sot32 => "SOT-32 (ST's TO-126)",
            Self::To220 => "TO-220",
            Self::To220x5 => "TO-220, 5 leads",
            Self::To220x11 => "TO-220, 11 leads",
            Self::To18 => "TO-18 metal can",
            Self::To3 => "TO-3 metal can",
            Self::Sot23 => "SOT-23",
            Self::Dip8 => "DIP-8",
            Self::Dip14 => "DIP-14",
            Self::Dip16 => "DIP-16",
            Self::AxialDiode => "Axial diode",
            Self::Other => "Another package",
        }
    }

    /// How to hold the part so that it matches the drawing.
    pub fn view(self) -> &'static str {
        match self {
            Self::To92 => "Flat side facing you, leads down",
            Self::To126 | Self::To220 | Self::To220x5 | Self::To220x11 => {
                "Printed side facing you, leads down"
            }
            Self::Sot32 => "Printed side facing you, leads down. ST counts from the right",
            Self::To18 | Self::To3 => "From below, leads pointing at you",
            Self::Sot23 | Self::Dip8 | Self::Dip14 | Self::Dip16 => "From above",
            Self::AxialDiode => "The band marks the cathode",
            Self::Other => "The datasheet shows where pin 1 is",
        }
    }

    /// `None` if it can have any number of pins.
    pub fn pin_count(self) -> Option<usize> {
        Some(match self {
            Self::AxialDiode => 2,
            Self::To92
            | Self::To126
            | Self::Sot32
            | Self::To220
            | Self::To18
            | Self::To3
            | Self::Sot23 => 3,
            Self::To220x5 => 5,
            Self::Dip8 => 8,
            Self::To220x11 => 11,
            Self::Dip14 => 14,
            Self::Dip16 => 16,
            Self::Other => return None,
        })
    }
}

impl Part {
    /// The first package whose pin order isn't the same in every datasheet listed.
    pub fn conflicting_package(&self) -> Option<Package> {
        let pinouts: Vec<_> = self.datasheets.iter().flat_map(|d| &d.pinouts).collect();
        pinouts
            .iter()
            .enumerate()
            .find(|(index, pinout)| {
                let (package, order) = pinout.drawn_order();
                pinouts[..*index].iter().any(|other| {
                    let (other_package, other_order) = other.drawn_order();
                    other_package == package && other_order != order
                })
            })
            .map(|(_, pinout)| pinout.package)
    }

    fn numbers(&self) -> impl Iterator<Item = String> {
        std::iter::once(&self.name)
            .chain(&self.aliases)
            .map(|number| simplify(number))
    }

    /// The numbers to offer when it isn't known which one is meant.
    pub fn main_numbers(&self) -> Vec<&str> {
        // An entry for several parts, such as "BC546 to BC550", has a name that isn't a number.
        if !self.name.contains(' ') || self.aliases.is_empty() {
            return vec![&self.name];
        }
        let is_variant = |alias: &str| {
            let mut others = self.aliases.iter();
            others.any(|other| other != alias && alias.contains(other.as_str()))
        };
        self.aliases
            .iter()
            .map(String::as_str)
            .filter(|alias| !is_variant(alias))
            .collect()
    }

    /// Whether [`search`] would find it.
    fn fits(&self, query: &str) -> bool {
        let words = query.trim().to_lowercase();
        let wanted = simplify(query);
        words.is_empty() || !wanted.is_empty() && self.rank(&wanted, &words).is_some()
    }

    /// How well the part fits a simplified search. Lower is better.
    fn rank(&self, wanted: &str, words: &str) -> Option<u8> {
        let by_number = self
            .numbers()
            .filter_map(|number| {
                if number == wanted {
                    Some(0)
                } else if number.starts_with(wanted) {
                    Some(1)
                } else if is_suffixed(wanted, &number) {
                    Some(2)
                } else if number.contains(wanted) {
                    Some(3)
                } else {
                    None
                }
            })
            .min();
        by_number.or_else(|| {
            let text = format!("{} {}", self.kind, self.group).to_lowercase();
            words
                .split_whitespace()
                .all(|word| text.contains(word))
                .then_some(4)
        })
    }
}

/// The part with this exact number, with or without a maker's suffix.
pub fn find(number: &str) -> Option<&'static Part> {
    let wanted = simplify(number);
    let look = |fit: fn(&str, &str) -> bool| {
        let fits = |part: &&&Part| part.numbers().any(|number| fit(&wanted, &number));
        // A later version of the app may add a part that the user already has.
        let own = all().iter().filter(|part| part.origin == Origin::Own);
        own.chain(all()).find(fits).copied()
    };
    look(|wanted, number| wanted == number).or_else(|| look(is_suffixed))
}

/// True when `wanted` is `number` with a maker's suffix, such as TL072CP for TL072.
pub(crate) fn is_suffixed(wanted: &str, number: &str) -> bool {
    // A digit would make it a different part: 2N39045 isn't a 2N3904.
    number.len() >= 4
        && wanted
            .strip_prefix(number)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()))
}

pub(crate) fn simplify(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// Finds parts by number, with or without a maker's suffix, or by words such as "dual op-amp".
/// The best matches come first. An empty search finds everything.
pub fn search(query: &str) -> Vec<&'static Part> {
    let words = query.trim().to_lowercase();
    if words.is_empty() {
        return all().to_vec();
    }
    let wanted = simplify(query);
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<_> = all()
        .iter()
        .copied()
        .filter_map(|part| Some((part.rank(&wanted, &words)?, part)))
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, part)| part).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn names(query: &str) -> Vec<&str> {
        search(query)
            .iter()
            .map(|part| part.name.as_str())
            .collect()
    }

    fn pins(name: &str, sheet: usize) -> Vec<&str> {
        let part = all().iter().find(|part| part.name == name).unwrap();
        let pinout = &part.datasheets[sheet].pinouts[0];
        pinout.pins.iter().map(String::as_str).collect()
    }

    #[test]
    fn every_entry_is_complete() {
        let mut seen = HashSet::new();
        for part in all() {
            assert!(seen.insert(&part.name), "{} is listed twice", part.name);
            assert!(!part.datasheets.is_empty(), "{}", part.name);
            assert!(
                part.datasheets.iter().any(|d| !d.pinouts.is_empty()) || !part.notes.is_empty(),
                "{} has no pin order and doesn't say why",
                part.name
            );
            for sheet in &part.datasheets {
                assert!(sheet.url.starts_with("http"), "{}", part.name);
                for pinout in &sheet.pinouts {
                    assert_eq!(
                        Some(pinout.pins.len()),
                        pinout.package.pin_count(),
                        "{}",
                        part.name
                    );
                }
            }
        }
    }

    #[test]
    fn a_number_belongs_to_one_part() {
        let mut seen = HashSet::new();
        for part in all() {
            for number in part.numbers().collect::<HashSet<_>>() {
                assert!(seen.insert(number.clone()), "{number} is in two parts");
            }
        }
    }

    #[test]
    fn finds_parts_the_way_they_are_printed() {
        assert_eq!(names("tl072")[0], "TL072");
        assert_eq!(names("TL072CP")[0], "TL072");
        assert_eq!(names("bc549c")[0], "BC546 to BC550");
        assert_eq!(names("C1815")[0], "2SC1815");
        assert_eq!(names("K170")[0], "2SK170 and LSK170");
        assert_eq!(names("JRC4558D")[0], "RC4558");
        assert_eq!(names("7805")[0], "7805 to 7824");
        assert!(names("dual op-amp").contains(&"NE5532"));
        assert!(names("2N39045").is_empty());
        assert!(names("zzz").is_empty());
        assert!(names("--").is_empty());
        assert_eq!(search(" ").len(), all().len());
    }

    #[test]
    fn offers_the_numbers_an_entry_covers() {
        let numbers = |name| find(name).unwrap().main_numbers();
        assert_eq!(numbers("TL072CP"), ["TL072"]);
        assert_eq!(numbers("1N5818"), ["1N5817", "1N5818", "1N5819"]);
        assert_eq!(numbers("TIP41C"), ["TIP41", "TIP42"]);
        for part in all() {
            assert!(!part.main_numbers().is_empty(), "{}", part.name);
            for number in part.main_numbers() {
                assert!(std::ptr::eq(find(number).unwrap(), *part), "{number}");
            }
        }
        assert!(find("").is_none());
        assert!(find("BC5").is_none());
    }

    /// The classic mix-ups, where a mistake in the list would do damage.
    #[test]
    fn lookalikes_have_the_right_pin_order() {
        assert_eq!(pins("2N7000", 0), ["Source", "Gate", "Drain"]);
        assert_eq!(pins("BS170", 0), ["Drain", "Gate", "Source"]);
        assert_eq!(pins("7805 to 7824", 0), ["Input", "Ground", "Output"]);
        assert_eq!(pins("7905 to 7924", 0), ["Ground", "Input", "Output"]);
        assert_eq!(pins("78L05 to 78L15", 0), ["Output", "Ground", "Input"]);
        assert_eq!(pins("2N3904", 0), ["Emitter", "Base", "Collector"]);
        assert_eq!(pins("BC546 to BC550", 0), ["Collector", "Base", "Emitter"]);
    }

    #[test]
    fn warns_when_datasheets_disagree() {
        let part = |name| search(name)[0];
        assert_eq!(part("P2N2222A").conflicting_package(), Some(Package::To92));
        assert_eq!(part("MPSA18").conflicting_package(), None);
        // The same order in two packages isn't a disagreement.
        assert_eq!(part("J201").conflicting_package(), None);
        // ST's BD139 has the same leads as onsemi's, numbered from the other side.
        let mut bd139 = part("BD139").clone();
        assert_eq!(bd139.datasheets[1].pinouts[0].package, Package::Sot32);
        assert_eq!(bd139.conflicting_package(), None);
        bd139.datasheets[1].pinouts[0].pins.reverse();
        assert_eq!(bd139.conflicting_package(), Some(Package::Sot32));
    }
}
