//! Writes the circuit the way ngspice reads it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use eda_view::vector::NetId;

use super::circuit::{Circuit, Part};
use super::matching::{Device, Terminal, Unsettled, identify};
use super::models::{Library, Spread};
use super::setup::{Setup, is_ground};
use crate::units;

/// Low enough to count as a wire.
const CLOSED: f64 = 0.01;

/// A circuit that is ready to simulate.
#[derive(Debug, Clone, PartialEq)]
pub struct Netlist {
    /// Everything except the signal and what to calculate, for each spread of the JFETs.
    /// The signal belongs on a node called `signal`.
    decks: BTreeMap<u8, String>,
    pub output: NetId,
    pub input: NetId,
    pub ground: BTreeSet<NetId>,
    /// Peak volts and hertz.
    pub level: f64,
    pub frequency: f64,
    pub has_jfets: bool,
    /// What the app assumed or left out.
    pub notes: Vec<String>,
}

/// What stops a simulation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Blocked {
    pub parts: Vec<Unsettled>,
    /// Other things, as sentences.
    pub missing: Vec<String>,
}

pub fn write(circuit: &Circuit, setup: &Setup, library: &Library) -> Result<Netlist, Blocked> {
    let mut blocked = Blocked::default();
    let mut devices = vec![];
    let mut notes = vec![];
    for part in &circuit.parts {
        match identify(part, setup, library) {
            Ok(device) => devices.push((part, device)),
            Err(unsettled) => blocked.parts.push(unsettled),
        }
    }

    let mut quantity = |label: &str, text: &str, unit: &str| {
        let value = units::parse(text, unit).ok().filter(|value| *value > 0.0);
        if value.is_none() {
            blocked
                .missing
                .push(format!("{label}: “{text}” isn't a value"));
        }
        value.unwrap_or(1.0)
    };
    let level = quantity("Level", &setup.level, units::VOLT);
    let frequency = quantity("Frequency", &setup.frequency, units::HERTZ);
    let source = quantity("Source", &setup.source, units::OHM);
    let load = quantity("Load", &setup.load, units::OHM);
    if !(1.0..=100e3).contains(&frequency) {
        blocked
            .missing
            .push("The frequency has to be between 1 Hz and 100 kHz".to_owned());
    }

    let mut ground: BTreeSet<NetId> = circuit
        .nets
        .iter()
        .filter(|(_, name)| is_ground(name))
        .map(|(id, _)| *id)
        .collect();
    ground.extend(setup.ground.as_deref().and_then(|name| circuit.net(name)));
    if ground.is_empty() {
        blocked.missing.push("Pick the ground net".to_owned());
    }
    let mut supplies: Vec<(NetId, f64)> = vec![];
    for supply in &setup.supplies {
        let Some(net) = circuit.net(&supply.net) else {
            continue;
        };
        match units::parse(&supply.volts, units::VOLT) {
            Ok(volts) => {
                if !ground.contains(&net) && !supplies.iter().any(|(known, _)| *known == net) {
                    supplies.push((net, volts));
                }
            }
            Err(_) => blocked.missing.push(format!(
                "{}: “{}” isn't a voltage",
                supply.net, supply.volts
            )),
        }
    }
    let mut end = |name: &Option<String>, what: &str| {
        let net = name.as_deref().and_then(|name| circuit.net(name));
        match net {
            Some(net) if ground.contains(&net) => {
                blocked.missing.push(format!("The {what} is on ground"));
            }
            Some(_) => {}
            None => blocked
                .missing
                .push(format!("Pick the {what} on the drawing")),
        }
        net.unwrap_or_default()
    };
    let input = end(&setup.input, "input");
    let output = end(&setup.output, "output");
    if supplies.iter().any(|(net, _)| *net == input) {
        blocked.missing.push("The input is on a supply".to_owned());
    }
    if blocked != Blocked::default() {
        return Err(blocked);
    }

    let node = |net: Option<NetId>| match net {
        Some(net) if ground.contains(&net) => "0".to_owned(),
        Some(net) => format!("n{net}"),
        None => "open".to_owned(),
    };
    let mut body = String::new();
    let mut line = |text: std::fmt::Arguments| {
        let _ = writeln!(body, "{text}");
    };
    for (net, volts) in &supplies {
        line(format_args!(
            "Vsupply{net} {} 0 {volts:e}",
            node(Some(*net))
        ));
    }
    line(format_args!(
        "Rsource signal {} {source:e}",
        node(Some(input))
    ));
    line(format_args!("Rload {} 0 {load:e}", node(Some(output))));

    let mut models: BTreeMap<String, (String, super::models::Model)> = BTreeMap::new();
    let mut files = BTreeSet::new();
    let mut left_out = vec![];
    let mut assumed = BTreeSet::new();
    for (index, (part, device)) in devices.iter().enumerate() {
        let pin = |i: usize| node(part.pins.get(i).and_then(|pin| pin.net));
        // A part with a free end does nothing, but ngspice wants every end somewhere.
        let end = |i: usize| match pin(i).as_str() {
            "open" => format!("open{index}_{i}"),
            net => net.to_owned(),
        };
        match device {
            Device::Resistor(ohms) => {
                let ohms = ohms.max(CLOSED);
                line(format_args!("R{index} {} {} {ohms:e}", end(0), end(1)));
            }
            Device::Capacitor(farads) => {
                line(format_args!("C{index} {} {} {farads:e}", end(0), end(1)));
            }
            Device::Inductor(henries) => {
                line(format_args!("L{index} {} {} {henries:e}", end(0), end(1)));
            }
            Device::Pot { ohms, taper } => {
                let share = taper.at(setup.pot(&part.reference));
                for track in (0..part.pins.len()).step_by(3) {
                    // Even a pot at its end has some resistance.
                    let (low, high) = ((ohms * share).max(1.0), (ohms * (1.0 - share)).max(1.0));
                    let [first, wiper, last] = [0, 1, 2].map(|i| end(track + i));
                    line(format_args!("R{index}a{track} {first} {wiper} {low:e}"));
                    line(format_args!("R{index}b{track} {wiper} {last} {high:e}"));
                }
            }
            Device::Switch => {
                let second = setup.switches.get(&part.reference) == Some(&true);
                if part.pins.len() == 2 {
                    if second {
                        line(format_args!("R{index} {} {} {CLOSED}", end(0), end(1)));
                    }
                } else {
                    for pole in (0..part.pins.len()).step_by(3) {
                        let side = pole + if second { 2 } else { 0 };
                        let (from, to) = (end(pole + 1), end(side));
                        line(format_args!("R{index}a{pole} {from} {to} {CLOSED}"));
                    }
                }
            }
            Device::Battery { volts, pins } => {
                let supplied =
                    |net: &Option<NetId>| supplies.iter().any(|(id, _)| Some(*id) == *net);
                if pins.iter().any(supplied) {
                    continue;
                }
                if let [Some(positive), Some(negative)] = pins {
                    // A little resistance, so that two sources can't fight.
                    line(format_args!(
                        "V{index} battery{index} {} {volts:e}",
                        node(Some(*negative))
                    ));
                    line(format_args!(
                        "R{index} battery{index} {} 0.1",
                        node(Some(*positive))
                    ));
                }
            }
            Device::Active(active) => {
                let number = models.len();
                let (name, _) = models
                    .entry(format!("{:?} {}", active.model.file(), active.model.name))
                    .or_insert_with(|| (format!("model{number}"), active.model.clone()));
                if let Some(file) = active.model.file() {
                    files.insert(file.to_owned());
                }
                let (name, _) = active.model.define(name, Spread::Typical);
                for (copy, terminals) in active.copies.iter().enumerate() {
                    let nodes: Vec<String> = terminals
                        .iter()
                        .enumerate()
                        .map(|(i, terminal)| match terminal {
                            Terminal::Net(net) => node(Some(*net)),
                            Terminal::Open => format!("open{index}_{copy}_{i}"),
                            Terminal::MissingSupply { positive } => {
                                assumed.insert(part.reference.clone());
                                rail(&supplies, *positive)
                                    .map_or_else(|| "0".to_owned(), |net| node(Some(net)))
                            }
                        })
                        .collect();
                    line(format_args!("X{index}_{copy} {} {name}", nodes.join(" ")));
                }
            }
            Device::LeftOut(reason) => left_out.push((*part, *reason)),
        }
    }
    let assumed: Vec<String> = assumed.into_iter().collect();
    if !assumed.is_empty() {
        notes.push(format!(
            "{} shows no supply pins, so it runs from the highest and lowest supply",
            assumed.join(", ")
        ));
    }
    notes.extend(describe_left_out(&left_out));

    let has_jfets = models.values().any(|(_, model)| model.is_jfet());
    let texts: String = library
        .files
        .iter()
        .filter(|file| files.contains(&file.name))
        .map(|file| file.text.as_str())
        .collect();
    let decks = Spread::ALL
        .into_iter()
        .filter(|spread| has_jfets || *spread == Spread::Typical)
        .map(|spread| {
            let definitions: String = models
                .values()
                .map(|(name, model)| model.define(name, spread).1)
                .collect();
            (spread as u8, format!("{body}{definitions}{texts}"))
        })
        .collect();
    Ok(Netlist {
        decks,
        output,
        input,
        ground,
        level,
        frequency,
        has_jfets,
        notes,
    })
}

/// The highest supply, or the lowest if it is negative.
fn rail(supplies: &[(NetId, f64)], positive: bool) -> Option<NetId> {
    let sign = if positive { 1.0 } else { -1.0 };
    supplies
        .iter()
        .filter(|(_, volts)| volts * sign > 0.0)
        .max_by(|a, b| (a.1 * sign).total_cmp(&(b.1 * sign)))
        .map(|(net, _)| *net)
}

/// Connectors are never in a simulation, so only the others are worth a note.
fn describe_left_out(parts: &[(&Part, &'static str)]) -> Vec<String> {
    let mut reasons: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (part, reason) in parts {
        if *reason != "a connector or marking" {
            reasons.entry(reason).or_default().push(&part.reference);
        }
    }
    reasons
        .into_iter()
        .map(|(reason, parts)| format!("Left out: {} ({reason})", parts.join(", ")))
        .collect()
}

impl Netlist {
    /// The test signal for the frequency response and the waveforms.
    pub fn sine(&self) -> String {
        let (level, frequency) = (self.level, self.frequency);
        format!("Vsignal signal 0 DC 0 AC 1 SIN(0 {level:e} {frequency:e})\n")
    }

    pub fn deck(&self, spread: Spread) -> &str {
        let deck = self.decks.get(&(spread as u8));
        deck.or_else(|| self.decks.get(&(Spread::Typical as u8)))
            .map_or("", String::as_str)
    }
}
