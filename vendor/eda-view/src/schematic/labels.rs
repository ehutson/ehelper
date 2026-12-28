//! Label placement and the outlines around global and hierarchical labels.
//!
//! The proportions are KiCad's defaults, checked against `kicad-cli` plots.

use crate::kicad::sexp::SExp;
use crate::strokes::{text_width, HJustify, TextSpec, VJustify, SCH_DEFAULT_PEN};
use crate::vector::Prim;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LabelKind {
    Local,
    Global,
    /// Also the pins of a sheet symbol.
    Hierarchical,
}

/// Room around the text of labels, relative to its height. A project can set these.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabelStyle {
    /// Between a global label's text and its outline.
    pub box_margin: f64,
    /// Between a wire and the text of its label.
    pub text_gap: f64,
}

impl Default for LabelStyle {
    fn default() -> Self {
        Self {
            box_margin: 0.375,
            text_gap: 0.15,
        }
    }
}

/// Moves the text off the connection point, and returns the outline.
///
/// `spec` holds the label's position, and an angle pointing away from what the
/// label is attached to.
pub(crate) fn place(
    kind: LabelKind,
    shape: &str,
    spec: &mut TextSpec,
    style: &LabelStyle,
) -> Option<Prim> {
    let origin = spec.pos;
    let angle = spec.angle_deg.rem_euclid(360.0);
    let (sin, cos) = angle.to_radians().sin_cos();
    // `along` runs from the connection point into the label.
    let to_page = |along: f64, across: f64| {
        [
            origin[0] + along * cos + across * sin,
            origin[1] - along * sin + across * cos,
        ]
    };
    let vertical = (45.0..135.0).contains(&angle) || (225.0..315.0).contains(&angle);
    let backwards = (135.0..315.0).contains(&angle);
    let height = spec.size[1];

    spec.angle_deg = if vertical { 90.0 } else { 0.0 };
    spec.justify_h = if backwards {
        HJustify::Right
    } else {
        HJustify::Left
    };

    let points = match kind {
        LabelKind::Local => {
            spec.justify_v = VJustify::Bottom;
            let gap = style.text_gap * height + spec.thickness;
            if vertical {
                spec.pos[0] -= gap;
            } else {
                spec.pos[1] -= gap;
            }
            return None;
        }
        LabelKind::Global => {
            spec.justify_v = VJustify::Center;
            let margin = style.box_margin * height;
            let pointed_start = matches!(shape, "input" | "bidirectional" | "tri_state");
            let pointed_end = matches!(shape, "output" | "bidirectional" | "tri_state");
            let half = height / 2.0 + margin;
            // The sides stay clear of the pen, but the tips are not longer for it.
            let pen = if spec.bold { 5.0 } else { 8.0 };
            let pen = spec.size[0] / pen;
            let length = text_width(spec) + 2.0 * margin + 2.4 * pen;
            let side = half + pen;
            let start = if pointed_start { half } else { 0.0 };
            let tip = if pointed_end { half } else { 0.0 };
            spec.pos = to_page(
                margin + if pointed_start { 0.75 * height } else { 0.0 },
                0.0,
            );
            // KiCad centres the capitals slightly low.
            let drop = 0.0715 * height;
            spec.pos[usize::from(!vertical)] += drop;
            vec![
                [0.0, 0.0],
                [start, -side],
                [start + length, -side],
                [start + length + tip, 0.0],
                [start + length, side],
                [start, side],
                [0.0, 0.0],
            ]
        }
        LabelKind::Hierarchical => {
            spec.justify_v = VJustify::Center;
            let half = height / 2.0;
            spec.pos = to_page(style.text_gap * height + spec.size[0], 0.0);
            let outline: &[[f64; 2]] = match shape {
                "input" => &[[0., 0.], [1., -1.], [2., -1.], [2., 1.], [1., 1.], [0., 0.]],
                "output" => &[[2., 0.], [1., -1.], [0., -1.], [0., 1.], [1., 1.], [2., 0.]],
                "bidirectional" | "tri_state" => {
                    &[[0., 0.], [1., -1.], [2., 0.], [1., 1.], [0., 0.]]
                }
                _ => &[[0., -1.], [2., -1.], [2., 1.], [0., 1.], [0., -1.]],
            };
            outline.iter().map(|p| [p[0] * half, p[1] * half]).collect()
        }
    };
    Some(Prim::Polyline {
        points: points.iter().map(|p| to_page(p[0], p[1])).collect(),
        width: spec.thickness,
    })
}

/// A sheet pin is drawn from inside the sheet, so its arrow points the other way.
pub(crate) fn seen_from_inside(shape: &str) -> &str {
    match shape {
        "input" => "output",
        "output" => "input",
        other => other,
    }
}

/// The flag of a net class directive: a stem and a shape at the end of it.
///
/// An angle of zero points up.
pub(crate) fn flag(node: &SExp) -> Option<Vec<Prim>> {
    const SIZE: f64 = 0.508;
    let (x, y, angle) = node.at()?;
    let length = node.child_f64("length").unwrap_or(2.54);
    let (sin, cos) = angle.to_radians().sin_cos();
    // `up` runs along the stem.
    let to_page = |across: f64, up: f64| [x + across * cos - up * sin, y - across * sin - up * cos];
    let shape = node.child_str("shape").unwrap_or("dot");
    let round = |fill: bool, radius: f64| Prim::Circle {
        center: to_page(0.0, length),
        radius,
        fill,
        stroke: if fill { 0.0 } else { SCH_DEFAULT_PEN },
    };
    let line = |points: &[[f64; 2]]| Prim::Polyline {
        points: points.iter().map(|p| to_page(p[0], p[1])).collect(),
        width: SCH_DEFAULT_PEN,
    };
    let (stem, head) = match shape {
        "round" => (length - SIZE, round(false, SIZE)),
        "diamond" => (
            length - SIZE,
            line(&[
                [0.0, length - SIZE],
                [-2.0 * SIZE, length],
                [0.0, length + SIZE],
                [2.0 * SIZE, length],
                [0.0, length - SIZE],
            ]),
        ),
        "rectangle" => {
            let half = 0.8 * SIZE;
            (
                length - half,
                line(&[
                    [0.0, length - half],
                    [-2.0 * half, length - half],
                    [-2.0 * half, length + half],
                    [2.0 * half, length + half],
                    [2.0 * half, length - half],
                    [0.0, length - half],
                ]),
            )
        }
        _ => (length, round(true, SIZE / 2.0)),
    };
    Some(vec![line(&[[0.0, 0.0], [0.0, stem]]), head])
}
