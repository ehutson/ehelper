//! Decides what each part of a schematic is, electrically.

use std::collections::BTreeMap;

use eda_view::vector::NetId;

use super::circuit::{Part, Pin};
use super::models::{Family, Library, Model, zener};
use super::setup::{Pick, Setup, Taper, part_value, pot_value};
use crate::units;

pub const HENRY: &str = "H";

#[derive(Debug, Clone, PartialEq)]
pub enum Device {
    Resistor(f64),
    Capacitor(f64),
    Inductor(f64),
    /// One or more tracks, each with three pins, the wiper in the middle.
    Pot {
        ohms: f64,
        taper: Taper,
    },
    /// Two pins, or groups of three with the common pin in the middle.
    Switch,
    /// Positive pin first.
    Battery {
        volts: f64,
        pins: [Option<NetId>; 2],
    },
    Active(Box<Active>),
    /// Isn't in the circuit, for this reason.
    LeftOut(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Active {
    pub model: Model,
    /// For each copy of the model, what its nodes connect to.
    pub copies: Vec<Vec<Terminal>>,
}

/// Where a node of a model goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Terminal {
    Net(NetId),
    Open,
    /// A supply pin that isn't in the drawing.
    MissingSupply {
        positive: bool,
    },
}

/// A part that needs the user.
#[derive(Debug, Clone, PartialEq)]
pub struct Unsettled {
    pub reference: String,
    pub value: String,
    pub problem: String,
    pub choice: Choice,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    /// Ask for a value in this unit.
    Value(&'static str),
    /// Ask for a model of this kind.
    Model(Family),
}

/// Pins by what they do, once for each unit that works by itself.
type Jobs = BTreeMap<String, Terminal>;

/// What a part seems to be, before its value is looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    Resistor,
    Capacitor,
    Inductor,
    Pot,
    Switch,
    Fuse,
    Battery,
    Connector,
    KicadSource,
    Active(Family),
}

pub fn identify(part: &Part, setup: &Setup, library: &Library) -> Result<Device, Unsettled> {
    let pick = setup.picks.get(&part.reference);
    if pick == Some(&Pick::LeaveOut) {
        return Ok(Device::LeftOut("you left it out"));
    }
    if part.excluded || part.field("Sim.Enable") == Some("0") {
        return Ok(Device::LeftOut("not fitted, or excluded in KiCad"));
    }
    let shape = shape(part);
    let value = match pick {
        Some(Pick::Value(value)) => value,
        // KiCad can also keep the value with its simulation settings.
        _ if part.value.starts_with("${") => ["r", "c", "l"]
            .into_iter()
            .find_map(|key| parameter(part, key))
            .unwrap_or(&part.value),
        _ => &part.value,
    };
    let two = |device: fn(f64) -> Device, unit| match part_value(value, unit) {
        Some(value) => Ok(device(value)),
        None => Err(unsettled(
            part,
            match unit {
                units::FARAD => format!("“{value}” isn't clear. Write 100n or 0.1u, for example."),
                _ => format!("“{value}” isn't a value"),
            },
            Choice::Value(unit),
        )),
    };
    match shape {
        Shape::Resistor => two(Device::Resistor, units::OHM),
        Shape::Capacitor => two(Device::Capacitor, units::FARAD),
        Shape::Inductor => two(Device::Inductor, HENRY),
        Shape::Pot => match pot_value(value) {
            Some((ohms, taper)) => Ok(Device::Pot { ohms, taper }),
            None => Err(unsettled(
                part,
                format!("“{value}” isn't a value"),
                Choice::Value(units::OHM),
            )),
        },
        Shape::Switch => Ok(Device::Switch),
        Shape::Fuse => Ok(Device::Resistor(0.1)),
        Shape::Battery => Ok(battery(part)),
        Shape::Connector => Ok(Device::LeftOut("a connector or marking")),
        Shape::KicadSource => Ok(kicad_source(part)),
        Shape::Active(family) => {
            active(part, family, pick, library).map(|active| Device::Active(Box::new(active)))
        }
    }
}

fn unsettled(part: &Part, problem: String, choice: Choice) -> Unsettled {
    Unsettled {
        reference: part.reference.clone(),
        value: part.value.clone(),
        problem,
        choice,
    }
}

pub(crate) fn shape(part: &Part) -> Shape {
    let symbol = part.symbol.rsplit(':').next().unwrap_or_default();
    let symbol = symbol.to_uppercase();
    let letters: String = part
        .reference
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let pins = part.pins.len();
    let device = part.field("Sim.Device").unwrap_or_default();
    if ["V", "I"].contains(&device) || ["V", "I"].contains(&letters.as_str()) && pins == 2 {
        return Shape::KicadSource;
    }
    if symbol.contains("POTENTIOMETER") && pins >= 3 {
        return Shape::Pot;
    }
    // Models chosen in KiCad win over a guess.
    if part.field("Sim.Library").is_some() {
        return Shape::Active(family(part));
    }
    let known = family(part);
    if known != Family::Other {
        return Shape::Active(known);
    }
    match (letters.as_str(), pins) {
        ("R" | "RV" | "VR" | "RT" | "POT" | "TR", 2) => Shape::Resistor,
        ("R" | "RV" | "VR" | "P" | "POT" | "TR", 3 | 6) => Shape::Pot,
        ("C" | "CP" | "CV" | "VC", 2) => Shape::Capacitor,
        ("L", 2) => Shape::Inductor,
        ("F", 2) => Shape::Fuse,
        ("BT" | "BAT" | "B", 2) => Shape::Battery,
        ("S" | "SW" | "JP" | "SB", _) if pins == 2 || pins > 0 && pins.is_multiple_of(3) => {
            Shape::Switch
        }
        (
            "J" | "P" | "CN" | "CON" | "X" | "TP" | "H" | "MH" | "FID" | "JP" | "MK" | "LOGO" | "G"
            | "PAD" | "W",
            _,
        )
        | (_, 0) => Shape::Connector,
        ("D" | "LED" | "CR", 2) => Shape::Active(Family::Diode),
        // Such as Rload or Cin.
        (letters, 2) if letters.starts_with('R') => Shape::Resistor,
        (letters, 2) if letters.starts_with('C') => Shape::Capacitor,
        (letters, 2) if letters.starts_with('L') => Shape::Inductor,
        _ => Shape::Active(Family::Other),
    }
}

/// What the names of the pins say the part is.
fn family(part: &Part) -> Family {
    let has = |names: &[&str]| {
        names
            .iter()
            .all(|name| part.pins.iter().any(|pin| job_name(part, pin) == *name))
    };
    if has(&["B", "C", "E"]) {
        Family::Bjt
    } else if has(&["D", "G", "S"]) {
        Family::Fet
    } else if has(&["A", "K"]) && part.pins.len() <= 3 {
        Family::Diode
    } else if has(&["+", "-"]) && part.pins.len() >= 3 {
        Family::OpAmp
    } else {
        Family::Other
    }
}

/// The model kind for a part, and the pins that a model's nodes can go to.
pub fn pin_jobs(part: &Part) -> Option<(Family, Vec<String>)> {
    let Shape::Active(family) = shape(part) else {
        return None;
    };
    let mut names: Vec<String> = jobs(part, family)
        .first()
        .map(|jobs| jobs.keys().cloned().collect())
        .unwrap_or_default();
    names.sort_by_key(|name| (name.parse().unwrap_or(0), name.clone()));
    Some((family, names))
}

/// What a pin does. KiCad's own simulation settings know best.
fn job_name(part: &Part, pin: &Pin) -> String {
    let assigned = part.field("Sim.Pins").and_then(|pins| {
        pins.split_whitespace()
            .filter_map(|pair| pair.split_once('='))
            .find(|(number, _)| *number == pin.number)
            .map(|(_, job)| job)
    });
    let is_model_pin = part.field("Sim.Library").is_some();
    let name = assigned.filter(|_| !is_model_pin).unwrap_or(&pin.name);
    name.to_uppercase()
}

fn first_net(pins: &[&Pin]) -> Option<Terminal> {
    let mut nets = pins.iter().filter_map(|pin| pin.net);
    pins.first()?;
    Some(nets.next().map_or(Terminal::Open, Terminal::Net))
}

fn by_number(part: &Part) -> Jobs {
    part.pins
        .iter()
        .map(|pin| {
            let terminal = pin.net.map_or(Terminal::Open, Terminal::Net);
            (pin.number.clone(), terminal)
        })
        .collect()
}

/// The pins by what they do, for each unit of an op-amp or for the whole part.
fn jobs(part: &Part, family: Family) -> Vec<Jobs> {
    let named = |pins: &mut dyn Iterator<Item = &Pin>, names: &[&str]| {
        let found: Vec<&Pin> = pins
            .filter(|pin| names.contains(&job_name(part, pin).as_str()))
            .map(|pin| {
                part.pins
                    .iter()
                    .find(|p| p.number == pin.number)
                    .unwrap_or(pin)
            })
            .collect();
        first_net(&found)
    };
    if family != Family::OpAmp {
        let mut jobs = by_number(part);
        for job in family.terminals() {
            if let Some(terminal) = named(&mut part.pins.iter(), &[job]) {
                jobs.insert((*job).to_owned(), terminal);
            }
        }
        return vec![jobs];
    }
    const POSITIVE: &[&str] = &["V+", "VCC", "VDD", "VCC+", "VS+", "V_{CC}", "+V", "+VS"];
    const NEGATIVE: &[&str] = &[
        "V-", "VEE", "VSS", "VCC-", "VS-", "GND", "V_{EE}", "-V", "-VS", "VDD-",
    ];
    let supply = |names, positive| {
        named(&mut part.pins.iter(), names)
            .filter(|terminal| *terminal != Terminal::Open)
            .unwrap_or(Terminal::MissingSupply { positive })
    };
    let (positive, negative) = (supply(POSITIVE, true), supply(NEGATIVE, false));
    let mut units: Vec<u32> = part
        .pins
        .iter()
        .filter(|pin| job_name(part, pin) == "+")
        .map(|pin| pin.unit)
        .collect();
    units.dedup();
    let mut found = vec![];
    for unit in units {
        let pins = || part.pins.iter().filter(move |pin| pin.unit == unit);
        let output = named(
            &mut pins().filter(|pin| pin.kind == "output"),
            &["", "~", "OUT"],
        )
        .or_else(|| first_net(&pins().filter(|p| p.kind == "output").collect::<Vec<_>>()))
        .or_else(|| named(&mut pins(), &["OUT", "~", ""]));
        let inputs = (named(&mut pins(), &["+"]), named(&mut pins(), &["-"]));
        if let ((Some(plus), Some(minus)), Some(output)) = (inputs, output) {
            found.push(Jobs::from([
                ("+".to_owned(), plus),
                ("-".to_owned(), minus),
                ("V+".to_owned(), positive),
                ("V-".to_owned(), negative),
                ("OUT".to_owned(), output),
            ]));
        }
    }
    found
}

fn active(
    part: &Part,
    family: Family,
    pick: Option<&Pick>,
    library: &Library,
) -> Result<Active, Unsettled> {
    let jobs = jobs(part, family);
    let ask = |problem: String| unsettled(part, problem, Choice::Model(family));
    if let Some(Pick::Model { name, pins }) = pick {
        let model = library.named(name).cloned().or_else(|| {
            let volts = name.strip_suffix(" V Zener")?.parse().ok()?;
            Some(zener(volts))
        });
        let model = model.ok_or_else(|| ask(format!("The model {name} isn't there any more")))?;
        let pins = if pins.len() == model.nodes.len() {
            pins.clone()
        } else {
            usual_pins(&model, family)
        };
        return connect(&model, &pins, &jobs).map_err(ask);
    }
    if let (Some(file), Some(name)) = (part.field("Sim.Library"), part.field("Sim.Name")) {
        let model = library.in_file(file, name);
        let model = model.ok_or_else(|| {
            ask(format!(
                "KiCad says to use {name}, but its model file can't be used"
            ))
        })?;
        let pairs: Vec<(&str, &str)> = part
            .field("Sim.Pins")
            .unwrap_or_default()
            .split_whitespace()
            .filter_map(|pair| pair.split_once('='))
            .collect();
        let numbers: Vec<String> = model
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let pair = pairs.iter().find(|(_, to)| to.eq_ignore_ascii_case(node));
                pair.map_or_else(
                    || (index + 1).to_string(),
                    |(number, _)| (*number).to_owned(),
                )
            })
            .collect();
        return connect(model, &numbers, &[by_number(part)]).map_err(ask);
    }
    let model = match family {
        Family::Diode => diode(part, library),
        _ => library.for_value(&part.value, family).cloned(),
    };
    let Some(model) = model else {
        return Err(ask(if part.value.is_empty() {
            "It has no part number".to_owned()
        } else {
            format!("There is no model for “{}”", part.value)
        }));
    };
    let symbol = part.symbol.to_uppercase();
    let drawn_negative = ["PNP", "PMOS", "PJFET", "PJF"]
        .iter()
        .any(|k| symbol.contains(k));
    let drawn_positive = ["NPN", "NMOS", "NJFET", "NJF"]
        .iter()
        .any(|k| symbol.contains(k));
    if model.negative && drawn_positive || !model.negative && drawn_negative {
        return Err(ask(format!(
            "{} is drawn as the opposite polarity",
            part.value
        )));
    }
    if model.family == Family::Other && model.nodes.len() > 2 {
        return Err(ask(format!(
            "Check which pin goes to which node of {}",
            model.name
        )));
    }
    let pins = usual_pins(&model, family);
    connect(&model, &pins, &jobs).map_err(ask)
}

fn diode(part: &Part, library: &Library) -> Option<Model> {
    let text = format!("{} {}", part.symbol, part.value).to_uppercase();
    if let Some(model) = library.for_value(&part.value, Family::Diode) {
        return Some(model.clone());
    }
    if text.contains("ZENER") || text.contains("BZX") || text.contains("1N47") {
        return zener_voltage(&part.value).map(zener);
    }
    if text.contains("LED") {
        let color = ["YELLOW", "GREEN", "BLUE", "WHITE"]
            .into_iter()
            .find(|color| text.contains(color))
            .unwrap_or("RED");
        return library.named(&format!("{color} LED")).cloned();
    }
    None
}

/// The voltages of the 1 W series that starts with the 1N4728.
pub const ZENERS: [f64; 17] = [
    3.3, 3.6, 3.9, 4.3, 4.7, 5.1, 5.6, 6.2, 6.8, 7.5, 8.2, 9.1, 10.0, 11.0, 12.0, 13.0, 15.0,
];

/// Reads `9V1`, `BZX55C5V1` and `1N4739A`.
fn zener_voltage(value: &str) -> Option<f64> {
    let value = value.to_uppercase();
    if let Some(number) = value.strip_prefix("1N").and_then(|v| v.get(..4))
        && let Ok(number) = number.parse::<usize>()
        && let Some(volts) = number.checked_sub(4728).and_then(|i| ZENERS.get(i))
    {
        return Some(*volts);
    }
    let v = value.rfind('V')?;
    let is_digit = |c: char| c.is_ascii_digit() || c == '.';
    let start = value[..v].rfind(|c| !is_digit(c)).map_or(0, |i| {
        i + value[i..].chars().next().map_or(1, char::len_utf8)
    });
    let after = &value[v + 1..];
    let end = after.find(|c: char| !c.is_ascii_digit());
    let fraction = &after[..end.unwrap_or(after.len())];
    let volts: f64 = format!("{}.{fraction}0", value[start..v].trim_end_matches('.'))
        .parse()
        .or_else(|_| value[start..v].parse())
        .ok()?;
    (1.0..=200.0).contains(&volts).then_some(volts)
}

/// The usual job of each node, from its name or else from its place.
pub fn usual_pins(model: &Model, family: Family) -> Vec<String> {
    let jobs = family.terminals();
    let named = |node: &str| {
        let node = node.to_uppercase();
        let job = match node.as_str() {
            "IN+" | "INP" | "+IN" | "P" | "VINP" | "NONINV" | "VP" if family == Family::OpAmp => {
                "+"
            }
            "IN-" | "INN" | "-IN" | "N" | "VINN" | "INV" | "VN" if family == Family::OpAmp => "-",
            "VCC" | "VDD" | "VCC+" | "VS+" | "99" => "V+",
            "VEE" | "VSS" | "VCC-" | "VS-" | "GND" | "50" => "V-",
            "VOUT" | "O" => "OUT",
            other => other,
        };
        jobs.iter().find(|known| **known == job)
    };
    let by_name: Vec<_> = model.nodes.iter().filter_map(|node| named(node)).collect();
    let mut distinct = by_name.clone();
    distinct.sort();
    distinct.dedup();
    if distinct.len() == model.nodes.len() {
        return by_name.into_iter().map(|&job| job.to_owned()).collect();
    }
    if jobs.len() == model.nodes.len() {
        return jobs.iter().map(|&job| job.to_owned()).collect();
    }
    (1..=model.nodes.len()).map(|i| i.to_string()).collect()
}

fn connect(model: &Model, pins: &[String], jobs: &[Jobs]) -> Result<Active, String> {
    let mut copies = vec![];
    for jobs in jobs {
        let copy = pins.iter().map(|pin| {
            jobs.get(pin)
                .copied()
                .ok_or_else(|| format!("{} needs a pin “{pin}”, which this part lacks", model.name))
        });
        copies.push(copy.collect::<Result<_, _>>()?);
        // Numbers mean the whole part, not one of its units.
        if pins.iter().all(|pin| pin.parse::<u32>().is_ok()) {
            break;
        }
    }
    if copies.is_empty() {
        return Err("It isn't clear which pins are the inputs and the output".to_owned());
    }
    Ok(Active {
        model: model.clone(),
        copies,
    })
}

/// A value from KiCad's own simulation settings, such as `dc=9`.
fn parameter<'a>(part: &'a Part, name: &str) -> Option<&'a str> {
    let params = part.field("Sim.Params")?;
    let mut pairs = params.split_whitespace().filter_map(|p| p.split_once('='));
    let (_, value) = pairs.find(|(key, _)| key.eq_ignore_ascii_case(name))?;
    Some(value.trim_matches('"'))
}

fn battery(part: &Part) -> Device {
    let volts = part_value(&part.value, units::VOLT).unwrap_or(9.0);
    let positive = part
        .pins
        .iter()
        .position(|pin| pin.name == "+")
        .unwrap_or(0);
    let net = |index: usize| part.pins.get(index).and_then(|pin| pin.net);
    Device::Battery {
        volts,
        pins: [net(positive), net(1 - positive.min(1))],
    }
}

fn kicad_source(part: &Part) -> Device {
    let starts_i = part.reference.starts_with(['I', 'i']);
    let is_dc = part.field("Sim.Type").is_none_or(|kind| kind == "DC");
    let volts = parameter(part, "dc").or(Some(&*part.value));
    let volts = volts.and_then(|volts| part_value(volts, units::VOLT));
    match volts {
        Some(volts) if is_dc && part.field("Sim.Device") != Some("I") && !starts_i => {
            let Device::Battery { pins, .. } = battery(part) else {
                return Device::LeftOut("a source for KiCad's own simulator");
            };
            Device::Battery { volts, pins }
        }
        _ => Device::LeftOut("a source for KiCad's own simulator"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(reference: &str, value: &str, symbol: &str, pins: &[(&str, &str)]) -> Part {
        Part {
            reference: reference.to_owned(),
            value: value.to_owned(),
            symbol: symbol.to_owned(),
            pins: pins
                .iter()
                .zip(1..)
                .map(|((number, name), net)| Pin {
                    number: (*number).to_owned(),
                    name: (*name).to_owned(),
                    unit: 1,
                    net: Some(net),
                    ..Pin::default()
                })
                .collect(),
            ..Part::default()
        }
    }

    fn found(part: &Part) -> Device {
        identify(part, &Setup::default(), &Library::default()).unwrap()
    }

    #[test]
    fn transistors_connect_by_the_names_of_their_pins() {
        let q = part(
            "Q1",
            "BC549C",
            "Device:Q_NPN",
            &[("1", "E"), ("2", "B"), ("3", "C")],
        );
        let Device::Active(active) = found(&q) else {
            panic!("not a transistor");
        };
        // The model wants collector, base and emitter.
        assert_eq!(
            active.copies,
            [[Terminal::Net(3), Terminal::Net(2), Terminal::Net(1)]]
        );
        let upside_down = Part {
            symbol: "Device:Q_PNP".to_owned(),
            ..q
        };
        assert!(identify(&upside_down, &Setup::default(), &Library::default()).is_err());
    }

    #[test]
    fn the_supply_of_an_op_amp_may_be_missing() {
        let mut u = part(
            "U1",
            "TL072",
            "Amplifier_Operational:TL072",
            &[("1", ""), ("2", "-"), ("3", "+")],
        );
        u.pins[0].kind = "output".to_owned();
        let Device::Active(active) = found(&u) else {
            panic!("not an op-amp");
        };
        let missing = |positive| Terminal::MissingSupply { positive };
        assert_eq!(
            active.copies,
            [[
                Terminal::Net(3),
                Terminal::Net(2),
                missing(true),
                missing(false),
                Terminal::Net(1)
            ]]
        );
    }

    #[test]
    fn zeners_say_their_voltage() {
        for (value, volts) in [
            ("9V1", 9.1),
            ("BZX55C5V1", 5.1),
            ("1N4739A", 9.1),
            ("12V", 12.0),
            ("4.7V", 4.7),
        ] {
            assert_eq!(zener_voltage(value), Some(volts), "{value}");
        }
        assert_eq!(zener_voltage("D_Zener"), None);
    }

    #[test]
    fn unknown_parts_are_asked_about() {
        let chip = part(
            "U2",
            "PT2399",
            "Audio:PT2399",
            &[("1", "VCC"), ("2", "REF")],
        );
        let error = identify(&chip, &Setup::default(), &Library::default()).unwrap_err();
        assert!(error.problem.contains("PT2399"));
        let jack = part("J1", "Input", "Connector:Jack", &[("T", ""), ("S", "")]);
        assert!(matches!(found(&jack), Device::LeftOut(_)));
    }
}
