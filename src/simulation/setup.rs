//! What the user chose for a schematic: signal, supplies, knobs and models.

use std::collections::BTreeMap;

use eda_view::vector::NetId;
use serde::{Deserialize, Serialize};

use super::circuit::{Circuit, Part};
use super::models::Spread;
use crate::units;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    /// Nets, by name.
    pub input: Option<String>,
    pub output: Option<String>,
    pub ground: Option<String>,
    pub supplies: Vec<Supply>,
    /// Peak voltage, frequency and the resistances around the circuit, as typed.
    pub level: String,
    pub frequency: String,
    pub source: String,
    pub load: String,
    pub jfets: Spread,
    /// How far each pot is turned clockwise, from 0 to 1.
    pub pots: BTreeMap<String, f64>,
    /// Switches that are in their second position.
    pub switches: BTreeMap<String, bool>,
    /// Choices for parts that the app couldn't settle, or got wrong.
    pub picks: BTreeMap<String, Pick>,
    /// The pot that is shown at several positions.
    pub sweep: Option<String>,
    pub recording: RecordingSetup,
}

/// Which part of which recording goes through the circuit, as typed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingSetup {
    /// Without a path it's the app's own example.
    pub path: Option<String>,
    /// Seconds.
    pub start: String,
    pub length: String,
    /// The voltage of its loudest moment.
    pub peak: String,
}

impl Default for RecordingSetup {
    fn default() -> Self {
        Self {
            path: None,
            start: "0".to_owned(),
            length: "5".to_owned(),
            peak: "300m".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Supply {
    pub net: String,
    pub volts: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Pick {
    LeaveOut,
    /// A resistor, capacitor or inductor value.
    Value(String),
    Model {
        name: String,
        /// What each node of the model connects to: the job of a pin, such as `B`
        /// or `OUT`, or a pin number. Empty for the usual order.
        pins: Vec<String>,
    },
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            input: None,
            output: None,
            ground: None,
            supplies: vec![],
            level: "100m".to_owned(),
            frequency: "1k".to_owned(),
            source: "10k".to_owned(),
            load: "1M".to_owned(),
            jfets: Spread::default(),
            pots: BTreeMap::new(),
            switches: BTreeMap::new(),
            picks: BTreeMap::new(),
            sweep: None,
            recording: RecordingSetup::default(),
        }
    }
}

impl Setup {
    /// A first guess from the names in the schematic.
    pub fn guess(circuit: &Circuit) -> Self {
        let ground = ground(circuit);
        let ends = |words: &[&str]| {
            let net = jack(circuit, words, ground).or_else(|| net_called(circuit, words))?;
            (Some(net) != ground).then(|| circuit.nets[&net].clone())
        };
        Self {
            input: ends(&["IN", "INPUT", "GUITAR"]),
            output: ends(&["OUT", "OUTPUT", "AMP"]),
            ground: ground.map(|net| circuit.nets[&net].clone()),
            supplies: supplies(circuit, ground),
            ..Self::default()
        }
    }

    /// How far a pot is turned. Pots start in the middle.
    pub fn pot(&self, reference: &str) -> f64 {
        let turned = self.pots.get(reference).copied().unwrap_or(0.5);
        turned.clamp(0.0, 1.0)
    }
}

fn last_name(net: &str) -> String {
    net.rsplit('/').next().unwrap_or(net).to_uppercase()
}

fn ground(circuit: &Circuit) -> Option<NetId> {
    let called = |net: &str, names: &[&str]| names.contains(&last_name(net).as_str());
    let find = |names| {
        let mut nets = circuit.nets.iter();
        nets.find(|(_, name)| called(name, names))
            .map(|(id, _)| *id)
    };
    find(&["GND"])
        .or_else(|| find(GROUNDS))
        .or_else(|| find(&["VSS"]))
}

const GROUNDS: &[&str] = &[
    "GNDA", "AGND", "GNDREF", "GNDD", "DGND", "GNDPWR", "PGND", "SGND", "GROUND", "0", "0V",
    "EARTH", "CHASSIS",
];

/// Grounds with different names are drawn apart for the board, but are all 0 V.
pub fn is_ground(net: &str) -> bool {
    let name = last_name(net);
    name == "GND" || GROUNDS.contains(&name.as_str())
}

/// The signal pin of a jack or connector that is labelled with one of `words`.
fn jack(circuit: &Circuit, words: &[&str], ground: Option<NetId>) -> Option<NetId> {
    let labelled = |part: &&Part| {
        let label = format!("{} {}", part.reference, part.value).to_uppercase();
        let mut parts = label.split(|c: char| !c.is_ascii_alphabetic());
        let is_power = label
            .split(|c: char| !c.is_ascii_alphabetic())
            .any(|word| ["DC", "PWR", "POWER", "V"].contains(&word));
        let is_connector = ["J", "P", "X", "CN", "CON", "TP"].iter().any(|letters| {
            let rest = part.reference.strip_prefix(letters);
            rest.is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphabetic()))
        });
        is_connector && !is_power && parts.any(|word| words.contains(&word))
    };
    circuit.parts.iter().filter(labelled).find_map(|part| {
        let connected = |net: &NetId| Some(*net) != ground && circuit.pins_on(*net).count() > 1;
        let tip = part
            .pins
            .iter()
            .filter(|pin| ["T", "TIP"].contains(&pin.number.to_uppercase().as_str()))
            .chain(
                part.pins
                    .iter()
                    .filter(|p| p.name.eq_ignore_ascii_case("tip")),
            )
            .chain(&part.pins);
        tip.filter_map(|pin| pin.net).find(connected)
    })
}

fn net_called(circuit: &Circuit, words: &[&str]) -> Option<NetId> {
    let mut nets = circuit.nets.iter();
    nets.find(|(id, name)| {
        words.contains(&last_name(name).as_str()) && circuit.pins_on(**id).next().is_some()
    })
    .map(|(id, _)| *id)
}

fn supplies(circuit: &Circuit, ground: Option<NetId>) -> Vec<Supply> {
    let named: Vec<(&String, f64)> = circuit
        .nets
        .iter()
        .filter(|(id, _)| Some(**id) != ground && circuit.pins_on(**id).next().is_some())
        // A battery or source in the drawing says it better than a name.
        .filter(|(id, _)| !circuit.pins_on(**id).any(|(part, _)| is_source(part)))
        .filter_map(|(_, name)| Some((name, supply_voltage(name)?)))
        .collect();
    // Half of another supply is nearly always a bias made by a divider.
    let is_bias = |volts: f64| {
        named
            .iter()
            .any(|(_, other)| (volts * 2.0 - other).abs() < 0.01)
    };
    named
        .iter()
        .filter(|(_, volts)| !is_bias(*volts))
        .map(|(net, volts)| Supply {
            net: (*net).clone(),
            volts: volts.to_string(),
        })
        .collect()
}

fn is_source(part: &Part) -> bool {
    let is_numbered = |rest: &str| rest.starts_with(|c: char| c.is_ascii_digit());
    ["BT", "V"].iter().any(|letters| {
        part.reference
            .strip_prefix(letters)
            .is_some_and(is_numbered)
    })
}

/// The voltage that a net's name promises, such as `+9V`, `3V3` or `VCC`.
fn supply_voltage(net: &str) -> Option<f64> {
    let name = last_name(net);
    match name.as_str() {
        "VCC" | "VDD" | "V+" | "VBAT" => return Some(9.0),
        "VEE" | "V-" => return Some(-9.0),
        _ => {}
    }
    let (sign, rest) = match name.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, name.strip_prefix('+').unwrap_or(&name)),
    };
    let (whole, after) = rest.split_once('V')?;
    let is_number = |text: &str| text.chars().all(|c| c.is_ascii_digit() || c == '.');
    if whole.is_empty() || !is_number(whole) || after.starts_with("AC") {
        return None;
    }
    let end = after.find(|c: char| !c.is_ascii_digit());
    let fraction = &after[..end.unwrap_or(after.len())];
    let volts: f64 = if fraction.is_empty() {
        whole.parse().ok()?
    } else {
        format!("{whole}.{fraction}").parse().ok()?
    };
    (volts > 0.0).then_some(sign * volts)
}

/// Reads a part's value, which can have a tolerance, a voltage or a material after it.
pub fn part_value(text: &str, unit: &str) -> Option<f64> {
    let read = |text: &str| {
        let plain = match unit {
            // Capitals are common here, and there is no other meaning.
            units::FARAD => text
                .trim()
                .trim_end_matches(['F', 'f'])
                .replace('U', "u")
                .replace('N', "n")
                .replace('P', "p"),
            _ => text.trim().to_owned(),
        };
        units::parse(&plain, unit).ok()
    };
    let first = text
        .split([' ', '/', ',', ';', '_', '('])
        .find(|t| !t.is_empty());
    let value = read(text).or_else(|| read(first?))?;
    // A bare "0.1" on a capacitor means microfarads to one person and farads to KiCad.
    let settled = unit != units::FARAD || value == 0.0 || value < 0.05;
    (settled && value >= 0.0).then_some(value)
}

/// A pot's resistance, and how the track is made.
pub fn pot_value(text: &str) -> Option<(f64, Taper)> {
    let first = text.split([' ', '/', ',', '(']).find(|t| !t.is_empty())?;
    let lower = text.to_lowercase();
    let mut taper = if lower.contains("rev") {
        Taper::ReverseLog
    } else if lower.contains("log") || lower.contains("audio") {
        Taper::Log
    } else {
        Taper::Linear
    };
    let letter = |c: char| match c.to_ascii_uppercase() {
        'A' => Some(Taper::Log),
        'B' => Some(Taper::Linear),
        'C' => Some(Taper::ReverseLog),
        _ => None,
    };
    let mut value = first;
    if let Some(found) = first.chars().next().and_then(letter) {
        taper = found;
        value = &first[1..];
    } else if let Some(found) = first.chars().last().and_then(letter) {
        taper = found;
        value = &first[..first.len() - 1];
    }
    Some((part_value(value, units::OHM)?, taper))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taper {
    Linear,
    Log,
    ReverseLog,
}

impl Taper {
    /// The share of the track between the first pin and the wiper.
    pub fn at(self, turned: f64) -> f64 {
        // 10% in the middle, as audio pots have.
        let log = |x: f64| (81f64.powf(x) - 1.0) / 80.0;
        match self {
            Self::Linear => turned,
            Self::Log => log(turned),
            Self::ReverseLog => 1.0 - log(1.0 - turned),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Log => "audio",
            Self::ReverseLog => "reverse audio",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supplies_are_known_by_name() {
        for (name, volts) in [
            ("+9V", 9.0),
            ("/Power/9V", 9.0),
            ("-15V", -15.0),
            ("+3V3", 3.3),
            ("+4.5V", 4.5),
            ("+9VA", 9.0),
            ("VCC", 9.0),
        ] {
            assert_eq!(supply_voltage(name), Some(volts), "{name}");
        }
        for name in ["VREF", "12VAC", "Net-(D1-K)", "/VOL", "0V", "OUT"] {
            assert_eq!(supply_voltage(name), None, "{name}");
        }
    }

    #[test]
    fn values_are_read_as_people_write_them() {
        let ohms = |text| part_value(text, units::OHM);
        assert_eq!(ohms("4k7 1%"), Some(4700.0));
        assert_eq!(ohms("1M/0.25W"), Some(1e6));
        assert_eq!(ohms("DNP"), None);
        let farads = |text| part_value(text, units::FARAD);
        assert_eq!(farads("10uF/25V"), Some(10.0 * 1e-6));
        assert_eq!(farads("100nf"), Some(100.0 * 1e-9));
        assert_eq!(farads("1UF"), Some(1e-6));
        assert_eq!(farads("0.1"), None);
    }

    #[test]
    fn pots_have_a_taper() {
        assert_eq!(pot_value("A100k"), Some((1e5, Taper::Log)));
        assert_eq!(pot_value("100kB"), Some((1e5, Taper::Linear)));
        assert_eq!(pot_value("C1M"), Some((1e6, Taper::ReverseLog)));
        assert_eq!(pot_value("500k log"), Some((5e5, Taper::Log)));
        assert_eq!(pot_value("25k"), Some((25e3, Taper::Linear)));
        assert_eq!(pot_value("volume"), None);
        for taper in [Taper::Linear, Taper::Log, Taper::ReverseLog] {
            assert!(taper.at(0.0).abs() < 1e-12 && (taper.at(1.0) - 1.0).abs() < 1e-12);
        }
        assert!((Taper::Log.at(0.5) - 0.1).abs() < 1e-9);
    }
}
