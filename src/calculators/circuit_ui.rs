//! Drawing a [`Circuit`].

use std::f32::consts::PI;

use eframe::egui::{
    self, Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2,
};

use super::circuit::{Circuit, Label, Part, Point, Side, Symbol, Value};
use super::engine::{Calculator, Inputs, Outcome};

/// The largest size of one grid unit, in points.
const MAX_SCALE: f32 = 18.0;
/// Half the length of a resistor's or pot's body, in grid units.
const BODY: f32 = 1.0;

/// Draws the circuit as wide as the space allows. `focused` is the key of the
/// field being typed in; the part it belongs to is highlighted.
pub fn show(
    ui: &mut egui::Ui,
    calculator: &Calculator,
    circuit: &Circuit,
    inputs: &Inputs,
    outcome: Option<&Outcome>,
    focused: Option<&str>,
) {
    let labels: Vec<Option<(Label, Vec<String>)>> = circuit
        .parts
        .iter()
        .map(|part| {
            let label = part.label.clone()?;
            let lines = label
                .lines
                .iter()
                .map(|line| line.show(inputs, calculator.fields, outcome))
                .collect();
            Some((label, lines))
        })
        .collect();

    let mut bounds = Rect::NOTHING;
    for point in circuit.wires.iter().flatten() {
        bounds.extend_with(pos2(point[0], point[1]));
    }
    for (part, label) in circuit.parts.iter().zip(&labels) {
        bounds |= extent(part.symbol);
        if let Some((label, lines)) = label {
            bounds |= label_area(part.symbol, label.side, lines);
        }
    }
    let bounds = bounds.expand(0.3);
    let scale = (ui.available_width() / bounds.width()).min(MAX_SCALE);
    let (area, _) = ui.allocate_exact_size(bounds.size() * scale, egui::Sense::hover());

    for (index, (part, label)) in circuit.parts.iter().zip(&labels).enumerate() {
        let highlighted = is_about(part, focused);
        let color = if highlighted {
            ui.visuals().hyperlink_color
        } else {
            ui.visuals().text_color()
        };
        let pen = Pen {
            painter: ui.painter(),
            origin: area.min - bounds.min.to_vec2() * scale,
            scale,
            stroke: Stroke::new(if highlighted { 2.5 } else { 1.5 }, color),
        };
        pen.symbol(part.symbol);
        if let Some((label, lines)) = label {
            pen.label(part.symbol, label.side, lines);
        }
        if let Some(names) = field_names(calculator, part) {
            let hover = pen.rect(extent(part.symbol));
            let id = ui.scope_id().with(("part", index));
            ui.interact(hover, id, egui::Sense::hover())
                .on_hover_text(names);
        }
    }
    let pen = Pen {
        painter: ui.painter(),
        origin: area.min - bounds.min.to_vec2() * scale,
        scale,
        stroke: Stroke::new(1.5, ui.visuals().text_color()),
    };
    for wire in &circuit.wires {
        pen.line(wire);
    }
    for dot in circuit.dots() {
        pen.dot(dot, 0.17);
    }
}

fn fields_of(part: &Part) -> impl Iterator<Item = &'static str> {
    let lines = part.label.iter().flat_map(|label| &label.lines);
    lines.filter_map(|line| match line.value {
        Some(Value::Field(key)) => Some(key),
        _ => None,
    })
}

fn is_about(part: &Part, focused: Option<&str>) -> bool {
    fields_of(part).any(|key| Some(key) == focused)
}

/// What the form calls the part, to connect the two.
fn field_names(calculator: &Calculator, part: &Part) -> Option<String> {
    let names: Vec<&str> = fields_of(part)
        .filter_map(|key| calculator.fields.iter().find(|field| field.key == key))
        .map(|field| field.label)
        .collect();
    (!names.is_empty()).then(|| names.join(", "))
}

/// The space a symbol takes up, in grid units.
fn extent(symbol: Symbol) -> Rect {
    let around = |[x, y]: Point, left: f32, top: f32, right: f32, bottom: f32| {
        Rect::from_min_max(pos2(x - left, y - top), pos2(x + right, y + bottom))
    };
    match symbol {
        Symbol::Resistor { a, b }
        | Symbol::Capacitor { a, b }
        | Symbol::Diode { a, b }
        | Symbol::Led { a, b }
        | Symbol::Speaker { a, b } => {
            let (a, b) = (pos2(a[0], a[1]), pos2(b[0], b[1]));
            let across = if matches!(symbol, Symbol::Speaker { .. }) {
                1.2
            } else {
                0.7
            };
            let sideways = (b - a).normalized().rot90().abs() * across;
            Rect::from_two_pos(a, b).expand2(sideways)
        }
        Symbol::Pot { a, b, wiper } => {
            extent(Symbol::Resistor { a, b }).union(Rect::from_pos(pos2(wiper[0], wiper[1])))
        }
        Symbol::OpAmp { tip, .. } | Symbol::Amplifier { tip } => around(tip, 4.0, 2.0, 0.0, 2.0),
        Symbol::Npn { base: at } | Symbol::Jfet { gate: at } => around(at, 0.0, 2.0, 2.3, 2.0),
        Symbol::Transformer { top, .. } => around(top, 2.6, 0.0, 0.0, 6.0),
        Symbol::Regulator { input } => around(input, 0.0, 1.0, 4.0, 1.5),
        Symbol::Ground { at } => around(at, 0.6, 0.0, 0.6, 0.8),
        Symbol::Supply { at } => around(at, 0.5, 0.4, 0.5, 0.0),
        Symbol::Input { at } | Symbol::Output { at } => around(at, 0.25, 0.25, 0.25, 0.25),
    }
}

/// Text height and typical character width, in grid units.
const LINE_HEIGHT: f32 = 0.95;
const CHAR_WIDTH: f32 = 0.42;

/// Where a label is attached, and which corner of its text goes there.
fn anchor(symbol: Symbol, side: Side) -> (Pos2, Align2) {
    let body = extent(symbol);
    const GAP: f32 = 0.25;
    // A slanted diode leaves room next to its middle, inside its extent.
    let slanted = matches!(symbol, Symbol::Diode { a, b } if a[0] != b[0] && a[1] != b[1]);
    if slanted {
        return (body.center() + vec2(0.7, -0.7), Align2::LEFT_BOTTOM);
    }
    match side {
        Side::Left => (body.left_center() - vec2(GAP, 0.0), Align2::RIGHT_CENTER),
        Side::Right => (body.right_center() + vec2(GAP, 0.0), Align2::LEFT_CENTER),
        Side::Above => (
            body.center_top() - vec2(0.0, GAP / 2.0),
            Align2::CENTER_BOTTOM,
        ),
        Side::Below => (
            body.center_bottom() + vec2(0.0, GAP / 2.0),
            Align2::CENTER_TOP,
        ),
    }
}

fn label_area(symbol: Symbol, side: Side, lines: &[String]) -> Rect {
    let longest = lines.iter().map(|line| line.chars().count()).max();
    let size = vec2(
        longest.unwrap_or(0) as f32 * CHAR_WIDTH,
        lines.len() as f32 * LINE_HEIGHT,
    );
    let (at, align) = anchor(symbol, side);
    align.anchor_size(at, size)
}

struct Pen<'a> {
    painter: &'a Painter,
    origin: Pos2,
    scale: f32,
    stroke: Stroke,
}

impl Pen<'_> {
    fn at(&self, [x, y]: Point) -> Pos2 {
        self.origin + vec2(x, y) * self.scale
    }

    fn rect(&self, rect: Rect) -> Rect {
        Rect::from_min_max(
            self.at([rect.min.x, rect.min.y]),
            self.at([rect.max.x, rect.max.y]),
        )
    }

    fn line(&self, points: &[Point]) {
        let points = points.iter().map(|point| self.at(*point)).collect();
        self.painter.add(Shape::line(points, self.stroke));
    }

    fn dot(&self, at: Point, radius: f32) {
        self.painter
            .circle_filled(self.at(at), radius * self.scale, self.stroke.color);
    }

    fn filled(&self, points: &[Point]) {
        let points = points.iter().map(|point| self.at(*point)).collect();
        self.painter.add(Shape::convex_polygon(
            points,
            self.stroke.color,
            Stroke::NONE,
        ));
    }

    fn arrow(&self, from: Point, to: Point) {
        self.line(&[from, to]);
        let along = Along::new(from, to);
        let length = along.length;
        self.filled(&[
            to,
            along.point(length - 0.55, 0.25),
            along.point(length - 0.55, -0.25),
        ]);
    }

    fn text(&self, at: Point, align: Align2, text: &str, color: Color32) {
        let font = FontId::proportional((self.scale * 0.76).max(9.0));
        self.painter.text(self.at(at), align, text, font, color);
    }

    fn label(&self, symbol: Symbol, side: Side, lines: &[String]) {
        let area = label_area(symbol, side, lines);
        let align = match anchor(symbol, side).1.x() {
            egui::Align::Min => Align2::LEFT_CENTER,
            egui::Align::Center => Align2::CENTER_CENTER,
            egui::Align::Max => Align2::RIGHT_CENTER,
        };
        for (index, line) in lines.iter().enumerate() {
            let y = area.top() + (index as f32 + 0.5) * LINE_HEIGHT;
            let x = align.pos_in_rect(&area).x;
            self.text([x, y], align, line, self.stroke.color);
        }
    }

    fn symbol(&self, symbol: Symbol) {
        match symbol {
            Symbol::Resistor { a, b } => self.zigzag(a, b),
            Symbol::Pot { a, b, wiper } => {
                self.zigzag(a, b);
                let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
                let toward = Along::new(middle, wiper);
                self.arrow(wiper, toward.point(0.4, 0.0));
            }
            Symbol::Capacitor { a, b } => {
                let along = self.leads(a, b, 0.2);
                for x in [-0.2, 0.2] {
                    self.line(&[along.middle(x, -0.7), along.middle(x, 0.7)]);
                }
            }
            Symbol::Diode { a, b } => self.diode(a, b),
            Symbol::Led { a, b } => {
                self.diode(a, b);
                let along = Along::new(a, b);
                for x in [-0.3, 0.4] {
                    self.arrow(along.middle(x, -0.8), along.middle(x + 0.6, -1.7));
                }
            }
            Symbol::Speaker { a, b } => {
                let along = self.leads(a, b, 0.6);
                self.line(&[
                    along.middle(-0.6, -0.35),
                    along.middle(0.6, -0.35),
                    along.middle(0.6, 0.35),
                    along.middle(-0.6, 0.35),
                    along.middle(-0.6, -0.35),
                ]);
                self.line(&[
                    along.middle(-0.6, -0.35),
                    along.middle(-1.2, -1.1),
                    along.middle(1.2, -1.1),
                    along.middle(0.6, -0.35),
                ]);
            }
            Symbol::OpAmp {
                tip: [x, y],
                inverting_on_top,
            } => {
                self.triangle([x, y]);
                let minus = if inverting_on_top { y - 1.0 } else { y + 1.0 };
                let plus = 2.0 * y - minus;
                self.line(&[[x - 3.7, minus], [x - 3.1, minus]]);
                self.line(&[[x - 3.7, plus], [x - 3.1, plus]]);
                self.line(&[[x - 3.4, plus - 0.3], [x - 3.4, plus + 0.3]]);
            }
            Symbol::Amplifier { tip } => self.triangle(tip),
            Symbol::Npn { base: [x, y] } => {
                self.line(&[[x, y], [x + 1.0, y]]);
                self.line(&[[x + 1.0, y - 1.0], [x + 1.0, y + 1.0]]);
                self.line(&[[x + 1.0, y - 0.4], [x + 2.0, y - 1.2], [x + 2.0, y - 2.0]]);
                self.arrow([x + 1.0, y + 0.4], [x + 2.0, y + 1.2]);
                self.line(&[[x + 2.0, y + 1.2], [x + 2.0, y + 2.0]]);
            }
            Symbol::Jfet { gate: [x, y] } => {
                self.arrow([x, y], [x + 1.0, y]);
                self.line(&[[x + 1.0, y - 1.1], [x + 1.0, y + 1.1]]);
                for side in [-1.0, 1.0] {
                    self.line(&[
                        [x + 1.0, y + 0.8 * side],
                        [x + 2.0, y + 0.8 * side],
                        [x + 2.0, y + 2.0 * side],
                    ]);
                }
            }
            Symbol::Transformer {
                top: [x, y],
                tapped,
            } => self.transformer(x, y, tapped),
            Symbol::Regulator { input: [x, y] } => {
                self.line(&[[x, y], [x + 0.6, y]]);
                self.line(&[[x + 3.4, y], [x + 4.0, y]]);
                self.line(&[
                    [x + 0.6, y - 1.0],
                    [x + 3.4, y - 1.0],
                    [x + 3.4, y + 1.0],
                    [x + 0.6, y + 1.0],
                    [x + 0.6, y - 1.0],
                ]);
                self.line(&[[x + 2.0, y + 1.0], [x + 2.0, y + 1.5]]);
                self.text(
                    [x + 2.0, y],
                    Align2::CENTER_CENTER,
                    "Reg",
                    self.stroke.color,
                );
            }
            Symbol::Ground { at: [x, y] } => {
                self.line(&[[x, y], [x, y + 0.2]]);
                for (depth, half) in [(0.2, 0.6), (0.45, 0.38), (0.7, 0.15)] {
                    self.line(&[[x - half, y + depth], [x + half, y + depth]]);
                }
            }
            Symbol::Supply { at: [x, y] } => {
                self.line(&[[x, y], [x, y - 0.3]]);
                self.line(&[[x - 0.5, y - 0.3], [x + 0.5, y - 0.3]]);
            }
            Symbol::Input { at } | Symbol::Output { at } => {
                self.dot(at, 0.22);
            }
        }
    }

    /// Draws the leads of a part and returns its axis.
    fn leads(&self, a: Point, b: Point, half_body: f32) -> Along {
        let along = Along::new(a, b);
        self.line(&[a, along.middle(-half_body, 0.0)]);
        self.line(&[along.middle(half_body, 0.0), b]);
        along
    }

    fn zigzag(&self, a: Point, b: Point) {
        let along = self.leads(a, b, BODY);
        let mut points = vec![along.middle(-BODY, 0.0)];
        for step in 0..6 {
            let x = -BODY + (step as f32 + 0.5) * BODY / 3.0;
            let y = if step % 2 == 0 { 0.38 } else { -0.38 };
            points.push(along.middle(x, y));
        }
        points.push(along.middle(BODY, 0.0));
        self.line(&points);
    }

    fn diode(&self, a: Point, b: Point) {
        let along = self.leads(a, b, 0.45);
        self.filled(&[
            along.middle(-0.45, -0.5),
            along.middle(0.45, 0.0),
            along.middle(-0.45, 0.5),
        ]);
        self.line(&[along.middle(0.45, -0.5), along.middle(0.45, 0.5)]);
    }

    /// The outline of an amplifier, whose slanted sides meet at `tip`.
    fn triangle(&self, [x, y]: Point) {
        self.line(&[[x, y], [x - 4.0, y - 2.0], [x - 4.0, y + 2.0], [x, y]]);
    }

    fn transformer(&self, x: f32, y: f32, tapped: bool) {
        for core in [1.15, 1.4] {
            self.line(&[[x - core, y + 0.6], [x - core, y + 5.4]]);
        }
        // Four half-circle turns on each side of the core.
        for (line, bulge) in [(x - 0.4, -1.0), (x - 2.15, 1.0)] {
            let turns = (0..=48).map(|step| {
                let turn = step as f32 / 12.0;
                let angle = turn.fract() * PI;
                let within = if step == 48 { 4.0 } else { turn.floor() };
                let along = (1.0 - angle.cos()) / 2.0;
                [
                    line + bulge * 0.45 * angle.sin(),
                    y + 1.0 + within + if step == 48 { 0.0 } else { along },
                ]
            });
            self.line(&turns.collect::<Vec<_>>());
        }
        self.line(&[[x, y], [x - 0.4, y], [x - 0.4, y + 1.0]]);
        self.line(&[[x, y + 6.0], [x - 0.4, y + 6.0], [x - 0.4, y + 5.0]]);
        for (end, coil) in [(y, y + 1.0), (y + 6.0, y + 5.0)] {
            self.line(&[[x - 2.6, end], [x - 2.15, end], [x - 2.15, coil]]);
        }
        if tapped {
            self.line(&[[x, y + 3.0], [x - 0.4, y + 3.0]]);
        }
    }
}

/// Coordinates along and across the line between two points.
struct Along {
    start: Pos2,
    direction: Vec2,
    length: f32,
}

impl Along {
    fn new(a: Point, b: Point) -> Self {
        let (a, b) = (pos2(a[0], a[1]), pos2(b[0], b[1]));
        Self {
            start: a,
            direction: (b - a).normalized(),
            length: a.distance(b),
        }
    }

    fn point(&self, along: f32, across: f32) -> Point {
        let sideways = vec2(-self.direction.y, self.direction.x);
        let point = self.start + self.direction * along + sideways * across;
        [point.x, point.y]
    }

    /// Like [`Self::point`], but measured from the middle.
    fn middle(&self, along: f32, across: f32) -> Point {
        self.point(self.length / 2.0 + along, across)
    }
}
