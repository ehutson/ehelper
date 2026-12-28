//! Circuit diagrams for the calculators, as data.
//!
//! Positions are in grid units, with y pointing down. Drawing is up to
//! `circuit_ui`, and the tests here check that a diagram matches its formula.

use super::engine::{Inputs, Outcome};
use crate::units;

pub type Point = [f32; 2];

#[derive(Debug, Clone, Default)]
pub struct Circuit {
    pub wires: Vec<Vec<Point>>,
    /// Places where crossing or branching wires are joined.
    pub joints: Vec<Point>,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone)]
pub struct Part {
    pub symbol: Symbol,
    pub label: Option<Label>,
}

/// A part with two ends runs from `a` to `b`; its leads fill any extra length.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Symbol {
    Resistor {
        a: Point,
        b: Point,
    },
    Capacitor {
        a: Point,
        b: Point,
    },
    /// `a` is the anode.
    Diode {
        a: Point,
        b: Point,
    },
    /// `a` is the anode.
    Led {
        a: Point,
        b: Point,
    },
    Speaker {
        a: Point,
        b: Point,
    },
    /// `a` is the end the wiper reaches at 100%.
    Pot {
        a: Point,
        b: Point,
        wiper: Point,
    },
    /// Points right. `inverting_on_top` says which input is where.
    OpAmp {
        tip: Point,
        inverting_on_top: bool,
    },
    /// A power amplifier drawn as a triangle with one input, pointing right.
    Amplifier {
        tip: Point,
    },
    /// The base is at `base`; the collector and emitter are 2 right and 2 up or down.
    Npn {
        base: Point,
    },
    /// The gate is at `gate`; the drain and source are 2 right and 2 up or down.
    Jfet {
        gate: Point,
    },
    /// The secondary runs down 6 from `top`, with a tap in the middle if there is one.
    Transformer {
        top: Point,
        tapped: bool,
    },
    /// A box 4 wide with its input at `input`, output opposite and ground below.
    Regulator {
        input: Point,
    },
    Ground {
        at: Point,
    },
    Supply {
        at: Point,
    },
    Input {
        at: Point,
    },
    Output {
        at: Point,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub lines: Vec<Line>,
    pub side: Side,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Above,
    Below,
}

/// One line of a label: some fixed text, a value, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: &'static str,
    pub value: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    /// What was typed into the field with this key.
    Field(&'static str),
    /// The result with this label.
    Result(&'static str),
}

/// A line that shows what was typed into a field.
pub fn field(key: &'static str) -> Line {
    named("", key)
}

/// A line that shows some text and then what was typed into a field.
pub fn named(text: &'static str, key: &'static str) -> Line {
    Line {
        text,
        value: Some(Value::Field(key)),
    }
}

/// A line that shows a calculated value.
pub fn result(label: &'static str) -> Line {
    Line {
        text: "",
        value: Some(Value::Result(label)),
    }
}

pub fn text(text: &'static str) -> Line {
    Line { text, value: None }
}

fn near(a: Point, b: Point) -> bool {
    (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
}

impl Circuit {
    /// Where to draw a dot: at each joint, and wherever three or more ends meet.
    pub fn dots(&self) -> Vec<Point> {
        let mut ends: Vec<Point> = self
            .parts
            .iter()
            .flat_map(|part| part.symbol.terminals())
            .collect();
        for wire in &self.wires {
            ends.extend(wire.first().into_iter().chain(wire.last()));
        }
        let mut dots = self.joints.clone();
        for end in &ends {
            let meeting = ends.iter().filter(|other| near(**other, *end)).count();
            if meeting >= 3 && !dots.iter().any(|dot| near(*dot, *end)) {
                dots.push(*end);
            }
        }
        dots
    }

    pub fn wire(&mut self, points: &[Point]) -> &mut Self {
        self.wires.push(points.to_vec());
        self
    }

    pub fn join(&mut self, at: Point) -> &mut Self {
        self.joints.push(at);
        self
    }

    /// Adds a part without a label.
    pub fn plain(&mut self, symbol: Symbol) -> &mut Self {
        self.parts.push(Part {
            symbol,
            label: None,
        });
        self
    }

    pub fn part<const N: usize>(
        &mut self,
        symbol: Symbol,
        side: Side,
        lines: [Line; N],
    ) -> &mut Self {
        self.parts.push(Part {
            symbol,
            label: Some(Label {
                lines: lines.to_vec(),
                side,
            }),
        });
        self
    }

    pub fn ground(&mut self, at: Point) -> &mut Self {
        self.plain(Symbol::Ground { at })
    }

    pub fn input(&mut self, at: Point) -> &mut Self {
        self.part(Symbol::Input { at }, Side::Left, [text("In")])
    }

    pub fn output(&mut self, at: Point) -> &mut Self {
        self.part(Symbol::Output { at }, Side::Above, [text("Out")])
    }
}

impl Line {
    /// The text to show, with `?` for a value that isn't known yet.
    pub fn show(
        &self,
        inputs: &Inputs,
        fields: &[super::Field],
        outcome: Option<&Outcome>,
    ) -> String {
        let value = match self.value {
            None => return self.text.to_owned(),
            Some(Value::Field(key)) => fields
                .iter()
                .find(|field| field.key == key)
                .and_then(|field| field.typed_value(inputs)),
            Some(Value::Result(label)) => outcome.and_then(|outcome| {
                let line = outcome.results.iter().find(|line| line.label == label)?;
                Some(line.value.clone())
            }),
        };
        let value = value.unwrap_or_else(|| "?".to_owned());
        if self.text.is_empty() {
            value
        } else {
            format!("{} {value}", self.text)
        }
    }
}

impl super::Field {
    /// The typed quantity in standard form, if it can be read.
    fn typed_value(&self, inputs: &Inputs) -> Option<String> {
        let super::engine::FieldKind::Quantity { unit } = self.kind else {
            return None;
        };
        let value = units::parse(inputs.choice(self.key), unit).ok()?;
        let shown = units::format(value, unit);
        Some(shown.trim_end_matches(units::RATIO).to_owned())
    }
}

impl Symbol {
    /// Where wires attach.
    pub fn terminals(self) -> Vec<Point> {
        let offset = |[x, y]: Point, dx: f32, dy: f32| [x + dx, y + dy];
        match self {
            Self::Resistor { a, b }
            | Self::Capacitor { a, b }
            | Self::Diode { a, b }
            | Self::Led { a, b }
            | Self::Speaker { a, b } => vec![a, b],
            Self::Pot { a, b, wiper } => vec![a, b, wiper],
            Self::OpAmp { tip, .. } => vec![
                offset(tip, -4.0, -1.0),
                offset(tip, -4.0, 1.0),
                tip,
                offset(tip, -2.0, -1.0),
            ],
            Self::Amplifier { tip } => {
                vec![offset(tip, -4.0, 0.0), tip, offset(tip, -2.0, -1.0)]
            }
            Self::Npn { base: at } | Self::Jfet { gate: at } => {
                vec![at, offset(at, 2.0, -2.0), offset(at, 2.0, 2.0)]
            }
            Self::Transformer { top, tapped } => {
                let mut ends = vec![top, offset(top, 0.0, 6.0)];
                if tapped {
                    ends.push(offset(top, 0.0, 3.0));
                }
                ends
            }
            Self::Regulator { input } => {
                vec![input, offset(input, 4.0, 0.0), offset(input, 2.0, 1.5)]
            }
            Self::Ground { at }
            | Self::Supply { at }
            | Self::Input { at }
            | Self::Output { at } => {
                vec![at]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::engine::{Calculator, FieldKind, to_db};
    use super::super::network::{GROUND, Network};
    use super::super::{ALL, find};
    use super::*;
    use std::collections::HashMap;

    /// Which points of a circuit are electrically the same.
    struct Nets {
        points: Vec<Point>,
        parent: Vec<usize>,
    }

    impl Nets {
        fn index(&mut self, point: Point) -> usize {
            if let Some(index) = self.points.iter().position(|p| near(*p, point)) {
                return index;
            }
            self.points.push(point);
            self.parent.push(self.parent.len());
            self.parent.len() - 1
        }

        fn net(&mut self, point: Point) -> usize {
            let mut index = self.index(point);
            while self.parent[index] != index {
                index = self.parent[index];
            }
            index
        }

        fn connect(&mut self, a: Point, b: Point) {
            let (a, b) = (self.net(a), self.net(b));
            self.parent[a] = b;
        }

        /// Reads the drawing the way a person would: wires connect at their ends,
        /// and elsewhere only where there is a joint.
        fn of(circuit: &Circuit) -> Self {
            let mut nets = Self {
                points: Vec::new(),
                parent: Vec::new(),
            };
            for wire in &circuit.wires {
                for pair in wire.windows(2) {
                    nets.connect(pair[0], pair[1]);
                }
            }
            for part in &circuit.parts {
                for terminal in part.symbol.terminals() {
                    nets.index(terminal);
                }
            }
            for joint in &circuit.joints {
                for (from, to) in segments(circuit) {
                    if on_segment(*joint, from, to) {
                        nets.connect(*joint, from);
                    }
                }
            }
            nets
        }
    }

    fn segments(circuit: &Circuit) -> impl Iterator<Item = (Point, Point)> {
        circuit
            .wires
            .iter()
            .flat_map(|wire| wire.windows(2).map(|pair| (pair[0], pair[1])))
    }

    fn on_segment(p: Point, a: Point, b: Point) -> bool {
        let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        let within = |i: usize| p[i] >= a[i].min(b[i]) - 0.01 && p[i] <= a[i].max(b[i]) + 0.01;
        cross.abs() < 0.01 && within(0) && within(1)
    }

    /// Every state worth drawing: the defaults, each choice, each preset, and
    /// each optional part both fitted and left out.
    fn variants(calculator: &Calculator) -> Vec<Inputs> {
        let mut variants = vec![calculator.defaults()];
        for preset in calculator.presets {
            let mut inputs = calculator.defaults();
            for (key, value) in preset.values {
                inputs.set(key, *value);
            }
            variants.push(inputs);
        }
        let mut vary = |field: &super::super::Field, values: &[&str]| {
            for base in variants.clone() {
                for value in values {
                    let mut inputs = base.clone();
                    inputs.set(field.key, *value);
                    if !variants.contains(&inputs) {
                        variants.push(inputs);
                    }
                }
            }
        };
        for field in calculator.fields {
            match &field.kind {
                FieldKind::Choice(options) => {
                    let keys: Vec<&str> = options.iter().map(|(key, _)| *key).collect();
                    vary(field, &keys);
                }
                // Parts that aren't there by default, or that can be left out.
                FieldKind::Quantity { .. } if field.default.is_empty() => vary(field, &["10"]),
                FieldKind::Quantity { .. } if field.hint.contains("eave empty") => {
                    vary(field, &[""]);
                }
                FieldKind::Quantity { .. } if field.hint.contains("Enter 0") => vary(field, &["0"]),
                FieldKind::Quantity { .. } => {}
            }
        }
        variants.retain(|inputs| (calculator.compute)(inputs).is_ok());
        variants
    }

    fn drawn() -> impl Iterator<Item = (&'static Calculator, Inputs, Circuit)> {
        ALL.iter().flat_map(|calculator| {
            let draw = calculator.circuit;
            variants(calculator)
                .into_iter()
                .filter_map(move |inputs| Some((calculator, inputs.clone(), draw?(&inputs))))
        })
    }

    #[test]
    fn labels_show_real_values() {
        for (calculator, inputs, circuit) in drawn() {
            let outcome = (calculator.compute)(&inputs).unwrap();
            for part in &circuit.parts {
                for line in part.label.iter().flat_map(|label| &label.lines) {
                    let shown = line.show(&inputs, calculator.fields, Some(&outcome));
                    assert!(!shown.contains('?'), "{}: {line:?}", calculator.id);
                    if let Some(Value::Field(key)) = line.value {
                        let field = calculator.fields.iter().find(|f| f.key == key).unwrap();
                        assert!(
                            field.is_shown(&inputs),
                            "{}: {key} is hidden",
                            calculator.id
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn nothing_is_left_unconnected() {
        for (calculator, inputs, circuit) in drawn() {
            let mut ends: Vec<Point> = circuit
                .parts
                .iter()
                .flat_map(|part| part.symbol.terminals())
                .collect();
            for wire in &circuit.wires {
                ends.extend([wire[0], wire[wire.len() - 1]]);
            }
            for (index, end) in ends.iter().enumerate() {
                let meets_end = ends
                    .iter()
                    .enumerate()
                    .any(|(other, p)| other != index && near(*p, *end));
                let meets_joint = circuit.joints.iter().any(|joint| near(*joint, *end));
                assert!(
                    meets_end || meets_joint,
                    "{}: loose end at {end:?} with {inputs:?}",
                    calculator.id
                );
            }
            for joint in &circuit.joints {
                let touching = segments(&circuit).any(|(a, b)| on_segment(*joint, a, b));
                assert!(touching, "{}: joint at {joint:?}", calculator.id);
            }
        }
    }

    /// Fields that hold a control's position rather than a part's value.
    const POSITIONS: [&str; 4] = ["treble", "mid", "bass", "tone"];

    /// Works out the response of a passive circuit from its drawing alone.
    fn response(calculator: &Calculator, inputs: &Inputs, circuit: &Circuit) -> Vec<[f64; 2]> {
        let outcome = (calculator.compute)(inputs).unwrap();
        let value = |part: &Part, unit: &str| {
            let label = part.label.as_ref().unwrap();
            let line = label.lines.iter().find(|line| match line.value {
                Some(Value::Field(key)) => !POSITIONS.contains(&key),
                other => other.is_some(),
            });
            match line.unwrap().value.unwrap() {
                Value::Field(key) => units::parse(inputs.choice(key), unit).unwrap(),
                Value::Result(name) => units::parse(outcome.value(name), unit).unwrap(),
            }
        };
        let position = |part: &Part| {
            let lines = &part.label.as_ref().unwrap().lines;
            lines
                .iter()
                .find_map(|line| match line.value {
                    Some(Value::Field(key)) => units::parse(inputs.choice(key), "%")
                        .ok()
                        .filter(|_| POSITIONS.contains(&key)),
                    _ => None,
                })
                .unwrap()
                / 100.0
        };

        let mut nets = Nets::of(circuit);
        let at = |wanted: fn(&Symbol) -> bool| {
            let part = circuit.parts.iter().find(|p| wanted(&p.symbol)).unwrap();
            part.symbol.terminals()[0]
        };
        let input = nets.net(at(|s| matches!(s, Symbol::Input { .. })));
        let output = nets.net(at(|s| matches!(s, Symbol::Output { .. })));
        let mut nodes = HashMap::from([(input, 1)]);
        for part in &circuit.parts {
            if let Symbol::Ground { at } = part.symbol {
                nodes.insert(nets.net(at), GROUND);
            }
        }
        let mut next = 2;
        let mut node = |nets: &mut Nets, point| {
            *nodes.entry(nets.net(point)).or_insert_with(|| {
                next += 1;
                next - 1
            })
        };

        let mut network = Network::driven_at(1, 0.0);
        for part in &circuit.parts {
            network = match part.symbol {
                Symbol::Resistor { a, b } => {
                    let (a, b) = (node(&mut nets, a), node(&mut nets, b));
                    network.resistor(a, b, value(part, units::OHM))
                }
                Symbol::Capacitor { a, b } => {
                    let (a, b) = (node(&mut nets, a), node(&mut nets, b));
                    network.capacitor(a, b, value(part, units::FARAD))
                }
                Symbol::Pot { a, b, wiper } => {
                    let ends = [a, wiper, b].map(|point| node(&mut nets, point));
                    let ohms = value(part, units::OHM);
                    network.pot(ends[0], ends[1], ends[2], ohms, position(part))
                }
                _ => network,
            };
        }
        let output = nodes[&output];
        let points = &outcome.response[0].points;
        points
            .iter()
            .map(|[f, _]| [*f, to_db(network.gain(output, *f))])
            .collect()
    }

    #[test]
    fn passive_drawings_behave_like_their_formulas() {
        for (id, changes) in [
            ("rc-filter", [("r", "10k"), ("c", "10n")]),
            ("rc-filter", [("type", "low-pass"), ("c", "10n")]),
            ("tone-stack-fmv", [("treble", "80"), ("bass", "20")]),
            ("tone-stack-fmv", [("mid", "10"), ("bass", "70")]),
            ("tone-big-muff", [("tone", "30"), ("load", "47k")]),
            ("tone-baxandall", [("treble", "70"), ("bass", "35")]),
            ("tone-baxandall", [("treble", "20"), ("load", "100k")]),
        ] {
            let calculator = find(id).unwrap();
            let mut inputs = calculator.defaults();
            for (key, value) in changes {
                inputs.set(key, value);
            }
            let circuit = calculator.circuit.unwrap()(&inputs);
            let outcome = (calculator.compute)(&inputs).unwrap();
            let drawn = response(calculator, &inputs, &circuit);
            for (drawn, formula) in drawn.iter().zip(&outcome.response[0].points) {
                assert!(
                    (drawn[1] - formula[1]).abs() < 0.05,
                    "{id} {changes:?}: drawing gives {drawn:?}, formula {formula:?}"
                );
            }
        }
    }
}
