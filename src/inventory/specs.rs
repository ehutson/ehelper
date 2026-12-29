//! What sets parts of one value apart: their type and ratings.

use std::collections::BTreeMap;

use super::entry::{CAPACITORS, INDUCTORS, POTS, RESISTORS};
use super::kind::{self, Kind};

/// In the order they are written after the type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rating {
    Tolerance,
    Power,
    Voltage,
    Current,
}

/// "metal film 1% 1/4W".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Specs {
    pub kind: Option<&'static Kind>,
    /// In percent, watts, volts and amperes.
    pub ratings: BTreeMap<Rating, f64>,
}

/// The groups that have specs.
pub const GROUPS: [&str; 4] = [RESISTORS, POTS, CAPACITORS, INDUCTORS];

impl Rating {
    pub fn name(self) -> &'static str {
        match self {
            Self::Tolerance => "Tolerance",
            Self::Power => "Power",
            Self::Voltage => "Voltage",
            Self::Current => "Current",
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Self::Tolerance => "%",
            Self::Power => "W",
            Self::Voltage => "V",
            Self::Current => "A",
        }
    }

    /// The usual ratings to pick from. Others can be typed.
    pub fn choices(group: &str) -> &'static [(Self, &'static [f64])] {
        match group {
            RESISTORS => &[
                (Self::Tolerance, &[0.1, 1.0, 2.0, 5.0, 10.0]),
                (Self::Power, &[0.125, 0.25, 0.5, 1.0, 2.0, 5.0]),
            ],
            POTS => &[
                (Self::Tolerance, &[10.0, 20.0]),
                (Self::Power, &[0.125, 0.25, 0.5, 1.0, 2.0]),
            ],
            CAPACITORS => &[
                (Self::Tolerance, &[1.0, 2.0, 5.0, 10.0, 20.0]),
                (
                    Self::Voltage,
                    &[
                        10.0, 16.0, 25.0, 35.0, 50.0, 63.0, 100.0, 250.0, 400.0, 630.0,
                    ],
                ),
            ],
            INDUCTORS => &[
                (Self::Tolerance, &[5.0, 10.0, 20.0]),
                (Self::Current, &[0.1, 0.5, 1.0, 2.0, 5.0]),
            ],
            _ => &[],
        }
    }

    pub fn write(self, value: f64) -> String {
        if self == Self::Power {
            for parts in [2, 4, 8, 16] {
                if is_same(value, 1.0 / f64::from(parts)) {
                    return format!("1/{parts}W");
                }
            }
        }
        if self == Self::Current && value < 1.0 {
            return format!("{}mA", plain(value * 1000.0));
        }
        format!("{}{}", plain(value), self.unit())
    }

    /// Reads "1%", "1/4W", "250mW", "6V3" or "1kV".
    pub fn read(word: &str) -> Option<(Self, f64)> {
        let word = word.to_lowercase();
        let word = ["±", "+/-", "+-"]
            .iter()
            .find_map(|sign| word.strip_prefix(sign))
            .unwrap_or(&word);
        let split = word.find(|c: char| !c.is_ascii_digit() && c != '.' && c != '/')?;
        let (number, unit) = word.split_at(split);
        let value = match number.split_once('/') {
            Some((above, below)) => above.parse::<f64>().ok()? / below.parse::<f64>().ok()?,
            None => number.parse().ok()?,
        };
        let (rating, scale) = match unit {
            "%" => (Self::Tolerance, 1.0),
            "w" => (Self::Power, 1.0),
            "mw" => (Self::Power, 1e-3),
            "v" | "vdc" | "vac" => (Self::Voltage, 1.0),
            "kv" => (Self::Voltage, 1e3),
            "a" => (Self::Current, 1.0),
            "ma" => (Self::Current, 1e-3),
            // The unit in place of the point, as in 6V3.
            _ => {
                let fraction = unit.strip_prefix(['v', 'w'])?;
                if fraction.is_empty() || !fraction.chars().all(|c| c.is_ascii_digit()) {
                    return None;
                }
                let value = format!("{number}.{fraction}").parse().ok()?;
                let rating = if unit.starts_with('v') {
                    Self::Voltage
                } else {
                    Self::Power
                };
                return Some((rating, value));
            }
        };
        let value = value * scale;
        (value.is_finite() && value > 0.0).then_some((rating, value))
    }

    /// Reads a field of a schematic, which may leave out the unit.
    pub fn read_field(self, text: &str) -> Option<f64> {
        let text = text.replace(' ', "");
        let read = |text: &str| Self::read(text).filter(|(rating, _)| *rating == self);
        read(&text)
            .or_else(|| read(&format!("{text}{}", self.unit())))
            .map(|(_, value)| value)
    }

    /// Whether a part with this rating will do where another is asked for.
    fn will_do(self, value: f64, wanted: f64) -> bool {
        is_same(value, wanted)
            || if self == Self::Tolerance {
                value < wanted
            } else {
                value > wanted
            }
    }
}

impl Specs {
    /// Takes the type and ratings out of the words that follow a value.
    pub fn take(group: &str, words: &mut Vec<String>) -> Self {
        let mut specs = Self::default();
        let mut index = 0;
        while index < words.len() {
            // "25 V" is one rating in two words.
            let joined = words.get(index + 1).map(|next| {
                let is_unit = ["%", "w", "mw", "v", "kv", "a", "ma", "vdc"];
                let is_unit = is_unit.contains(&next.to_lowercase().as_str());
                is_unit.then(|| format!("{}{next}", words[index]))
            });
            let (found, length) = match joined.flatten().and_then(|word| Rating::read(&word)) {
                Some(found) => (Some(found), 2),
                None => (Rating::read(&words[index]), 1),
            };
            // Resistors come in 1/4, with nothing more said.
            let found = found.or_else(|| {
                let is_power =
                    group == RESISTORS && ["1/2", "1/4", "1/8", "1/16"].contains(&&*words[index]);
                is_power
                    .then(|| Rating::read(&format!("{}W", words[index])))
                    .flatten()
            });
            match found {
                Some((rating, value)) if !specs.ratings.contains_key(&rating) => {
                    specs.ratings.insert(rating, value);
                    words.drain(index..index + length);
                }
                _ => index += 1,
            }
        }
        specs.kind = kind::take(group, words);
        specs
    }

    /// What a text that names no part can stand for: "metal film 1%", for each group it fits.
    pub fn named(text: &str) -> Vec<(&'static str, Self)> {
        let read = |group| {
            let mut words = text.split_whitespace().map(str::to_owned).collect();
            let specs = Self::take(group, &mut words);
            (words.is_empty() && !specs.is_empty()).then_some((group, specs))
        };
        GROUPS.into_iter().filter_map(read).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.kind.is_none() && self.ratings.is_empty()
    }

    /// Adds what isn't known yet from `other`.
    pub fn fill(&mut self, other: &Self) {
        self.kind = self.kind.or(other.kind);
        for (rating, value) in &other.ratings {
            self.ratings.entry(*rating).or_insert(*value);
        }
    }

    /// Whether everything in `wanted` is said here too.
    pub fn includes(&self, wanted: &Self) -> bool {
        self.has_kind(wanted)
            && wanted.ratings.iter().all(|(rating, wanted)| {
                let own = self.ratings.get(rating);
                own.is_some_and(|value| is_same(*value, *wanted))
            })
    }

    /// Whether a part with these specs will do for `wanted`: 1% for 5%, and 50 V for 25 V.
    pub fn will_do_for(&self, wanted: &Self) -> bool {
        self.has_kind(wanted)
            && wanted.ratings.iter().all(|(rating, wanted)| {
                let own = self.ratings.get(rating);
                own.is_some_and(|value| rating.will_do(*value, *wanted))
            })
    }

    fn has_kind(&self, wanted: &Self) -> bool {
        wanted
            .kind
            .is_none_or(|wanted| self.kind.is_some_and(|kind| kind.will_do_for(wanted)))
    }

    pub fn ratings_text(&self) -> String {
        let ratings = self.ratings.iter();
        let words: Vec<_> = ratings
            .map(|(rating, value)| rating.write(*value))
            .collect();
        words.join(" ")
    }

    pub fn text(&self) -> String {
        let kind = self.kind.map_or("", |kind| kind.name);
        format!("{kind} {}", self.ratings_text()).trim().to_owned()
    }
}

pub fn is_same(a: f64, b: f64) -> bool {
    (a - b).abs() <= a.abs() * 1e-6
}

fn plain(value: f64) -> String {
    let text = format!("{value:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_ratings() {
        for (text, written) in [
            ("1%", "1%"),
            ("±0.5%", "0.5%"),
            ("+/-10%", "10%"),
            ("0.25W", "1/4W"),
            ("1/4w", "1/4W"),
            ("250mW", "1/4W"),
            ("0.6W", "0.6W"),
            ("3W", "3W"),
            ("25v", "25V"),
            ("6V3", "6.3V"),
            ("1.6kV", "1600V"),
            ("50VDC", "50V"),
            ("500mA", "500mA"),
            ("2A", "2A"),
        ] {
            let read = Rating::read(text).map(|(rating, value)| rating.write(value));
            assert_eq!(read.as_deref(), Some(written), "{text}");
            let again = Rating::read(written).map(|(rating, value)| rating.write(value));
            assert_eq!(again.as_deref(), Some(written));
        }
        for text in [
            "", "%", "W", "V", "5mm", "1/0W", "0V", "1/2/3W", "x5%", "5", "µ", "v5",
        ] {
            assert_eq!(Rating::read(text), None, "{text}");
        }
        assert_eq!(Rating::Voltage.read_field("50"), Some(50.0));
        assert_eq!(Rating::Voltage.read_field("50 V"), Some(50.0));
        assert_eq!(Rating::Voltage.read_field("1%"), None);
        assert_eq!(Rating::Power.read_field("1/4"), Some(0.25));
    }

    #[test]
    fn takes_specs_and_leaves_the_rest() {
        for (group, text, specs, rest) in [
            (RESISTORS, "1/4W mf 1%", "metal film 1% 1/4W", ""),
            (RESISTORS, "1/4 carbon", "carbon film 1/4W", ""),
            (CAPACITORS, "25 V elco radial", "electrolytic 25V", "radial"),
            (CAPACITORS, "25V 50V", "25V", "50V"),
            (INDUCTORS, "500 mA", "500mA", ""),
        ] {
            let mut words = text.split(' ').map(str::to_owned).collect();
            assert_eq!(Specs::take(group, &mut words).text(), specs, "{text}");
            assert_eq!(words.join(" "), rest, "{text}");
        }
        assert_eq!(Specs::named("metal film 1%").len(), 1);
        assert_eq!(Specs::named("1%").len(), 4);
        assert!(Specs::named("9V battery").is_empty());
        assert!(Specs::named("").is_empty());
    }

    #[test]
    fn better_ratings_will_do() {
        let read = |text: &str| {
            let mut words = text.split(' ').map(str::to_owned).collect();
            Specs::take(CAPACITORS, &mut words)
        };
        for (own, wanted, expected) in [
            ("50V", "25V", true),
            ("16V", "25V", false),
            ("5%", "10%", true),
            ("10%", "5%", false),
            ("10%", "10%", true),
            ("film", "25V", false),
            ("film 50V 5%", "25V", true),
            ("polyester 100V", "film 63V", true),
            ("ceramic 100V", "film 63V", false),
        ] {
            assert_eq!(
                read(own).will_do_for(&read(wanted)),
                expected,
                "{own}, {wanted}"
            );
        }
    }
}
